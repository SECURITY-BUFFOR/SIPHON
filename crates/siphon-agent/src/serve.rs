//! The ports the agent listens on, and the connections of the people who open its pages.

use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use hyper::server::conn::{http1, http2};
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use rustix::net::sockopt::set_ipv6_v6only;
use siphon_protocol::message::PortReport;
use siphon_protocol::state::Site;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::time::{sleep, timeout};
use tokio_rustls::TlsAcceptor;
use tokio_util::sync::{CancellationToken, DropGuard};
use tokio_util::task::TaskTracker;
use uuid::Uuid;

use crate::Shared;
use crate::current::Current;
use crate::pages::{self, Visitor};
use crate::places::{Places, Seat};
use crate::tls::{ByHost, Certificates};

/// After this time a connection takes no more requests, and after `LAST` more it is cut.
const LIFETIME: Duration = Duration::from_secs(120);
const LAST: Duration = Duration::from_secs(60);
/// So long can a connection that made room still say goodbye.
const MOMENT: Duration = Duration::from_secs(2);
/// A port that could not be opened is tried again.
const RETRY: Duration = Duration::from_secs(5);
/// Largest beginning of a request, with its cookies. No browser sends this much.
const HEADERS_MAX: usize = 32 * 1024;

/// What does not work, by port and by site.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Conditions {
    pub ports: Vec<PortReport>,
    pub sites: BTreeMap<Uuid, String>,
}

/// Keeps the ports as the current state wants them; never returns.
pub async fn run(shared: Arc<Shared>, connections: TaskTracker) {
    let mut listeners = Listeners::new(shared.clone(), connections);
    let mut current = shared.current.subscribe();
    loop {
        let now = current.borrow_and_update().clone();
        let conditions = listeners.apply(&now).await;
        let retry = conditions.ports.iter().any(|p| p.problem.is_some());
        let changed = shared.conditions.send_if_modified(|now| {
            let changed = *now != conditions;
            *now = conditions;
            changed
        });
        if changed {
            shared.changed();
        }
        tokio::select! {
            changed = current.changed() => if changed.is_err() { return },
            () = sleep(RETRY), if retry => {}
        }
    }
}

struct Port {
    /// `None`: plain HTTP.
    certificates: Option<Arc<Certificates>>,
    accepting: tokio::task::JoinHandle<()>,
    /// Ends the port and lets its connections finish.
    stop: DropGuard,
}

pub struct Listeners {
    shared: Arc<Shared>,
    open: HashMap<u16, Port>,
    connections: TaskTracker,
    places: Arc<Places>,
}

impl Listeners {
    pub fn new(shared: Arc<Shared>, connections: TaskTracker) -> Self {
        Self {
            places: Arc::new(Places::new(shared.options.connections)),
            shared,
            open: HashMap::new(),
            connections,
        }
    }

    /// Opens and closes only the ports that changed.
    pub async fn apply(&mut self, current: &Current) -> Conditions {
        let mut wanted: BTreeMap<u16, Vec<&Site>> = BTreeMap::new();
        for site in current.state.iter().flat_map(|s| &s.sites) {
            wanted.entry(site.port).or_default().push(site);
        }
        let is_https = |sites: &[&Site]| sites.iter().any(|s| s.tls.is_some());
        let unwanted: Vec<u16> = self
            .open
            .iter()
            .filter(|(port, now)| {
                let sites = wanted.get(port);
                sites.is_none_or(|sites| is_https(sites) != now.certificates.is_some())
            })
            .map(|(port, _)| *port)
            .collect();
        for port in unwanted {
            if let Some(old) = self.open.remove(&port) {
                drop(old.stop);
                // Then the port is free again.
                let _ = old.accepting.await;
                tracing::info!("port {port} closed");
            }
        }

        let mut conditions = Conditions::default();
        for (number, sites) in wanted {
            let problem = match self.port(number, is_https(&sites)).await {
                Ok(port) => {
                    if let Some(certificates) = &port.certificates {
                        certificates.set(by_host(&sites, current, &mut conditions));
                    }
                    None
                }
                Err(e) => Some(port_problem(number, &e)),
            };
            conditions.ports.push(PortReport {
                port: number,
                problem,
            });
        }
        conditions
    }

    async fn port(&mut self, number: u16, https: bool) -> io::Result<&Port> {
        if !self.open.contains_key(&number) {
            let port = self.start(number, https).await?;
            tracing::info!("port {number} opened");
            self.open.insert(number, port);
        }
        self.open
            .get(&number)
            .ok_or_else(|| io::Error::other("the port is gone"))
    }

    async fn start(&self, number: u16, https: bool) -> io::Result<Port> {
        let listener = listen(number).await?;
        let certificates = https.then(Arc::<Certificates>::default);
        let acceptor = match &certificates {
            Some(c) => {
                let config = c.clone().config().map_err(io::Error::other)?;
                Some(TlsAcceptor::from(Arc::new(config)))
            }
            None => None,
        };
        let stop = CancellationToken::new();
        let accepting = Accepting {
            shared: self.shared.clone(),
            listener,
            port: number,
            acceptor,
            stop: stop.clone(),
            connections: self.connections.clone(),
            places: self.places.clone(),
        };
        Ok(Port {
            certificates,
            accepting: tokio::spawn(accepting.run()),
            stop: stop.drop_guard(),
        })
    }
}

/// For IPv6 and IPv4 together, also where the system would keep them apart.
fn listen_everywhere(port: u16) -> io::Result<TcpListener> {
    let socket = TcpSocket::new_v6()?;
    set_ipv6_v6only(&socket, false)?;
    socket.set_reuseaddr(true)?;
    socket.bind((Ipv6Addr::UNSPECIFIED, port).into())?;
    socket.listen(QUEUE)
}

/// For IPv6 and IPv4, or for IPv4 alone where there is no IPv6.
async fn listen(port: u16) -> io::Result<TcpListener> {
    match listen_everywhere(port) {
        Err(e) if matches!(e.raw_os_error(), Some(NO_IPV6 | NO_ADDRESS)) => {
            TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).await
        }
        result => result,
    }
}

/// How many connections the system keeps until the agent takes them.
const QUEUE: u32 = 1024;
/// `EAFNOSUPPORT` and `EADDRNOTAVAIL` on Linux.
const NO_IPV6: i32 = 97;
const NO_ADDRESS: i32 = 99;

fn port_problem(port: u16, e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::AddrInUse => {
            format!("Port {port} is used by another program on this machine.")
        }
        io::ErrorKind::PermissionDenied => {
            format!("The agent may not open port {port}. Start it with: sudo siphon-agent run")
        }
        _ => format!("Port {port} cannot be opened: {e}."),
    }
}

/// The certificates of the sites on one port, by the name a browser asks for. A site without one
/// answers nothing, and the server is told why.
fn by_host(sites: &[&Site], current: &Current, conditions: &mut Conditions) -> ByHost {
    let mut found = ByHost::new();
    for site in sites {
        match current.certificate(site.id) {
            Some(certificate) => {
                found.insert(site.host.to_ascii_lowercase(), certificate.clone());
            }
            None => {
                let problem = current.certificate_problem(site.id);
                conditions.sites.insert(site.id, problem);
            }
        }
    }
    found
}

struct Accepting {
    shared: Arc<Shared>,
    listener: TcpListener,
    port: u16,
    acceptor: Option<TlsAcceptor>,
    stop: CancellationToken,
    connections: TaskTracker,
    places: Arc<Places>,
}

impl Accepting {
    async fn run(self) {
        let next = async || {
            self.places.room().await;
            self.listener.accept().await
        };
        loop {
            let next = tokio::select! {
                next = next() => next,
                () = self.stop.cancelled() => return,
            };
            match next {
                Ok((tcp, from)) => self.answer(tcp, from),
                Err(e) => {
                    tracing::warn!("port {}: {e}", self.port);
                    // Such as too many open files; at once it would only happen again.
                    sleep(Duration::from_millis(100)).await;
                }
            }
        }
    }

    fn answer(&self, tcp: TcpStream, from: SocketAddr) {
        let Some(seat) = self.places.take(from.ip()) else {
            return;
        };
        let _ = tcp.set_nodelay(true);
        let talk = Talk {
            shared: self.shared.clone(),
            visitor: Visitor {
                ip: from.ip().to_canonical(),
                port: self.port,
            },
            seat: Arc::new(seat),
            stop: self.stop.clone(),
        };
        let acceptor = self.acceptor.clone();
        self.connections.spawn(async move {
            let Some(acceptor) = acceptor else {
                return talk.http1(tcp).await;
            };
            let time = talk.shared.options.header_time;
            let accepted = tokio::select! {
                accepted = timeout(time, acceptor.accept(tcp)) => accepted,
                () = talk.seat.given_away() => return,
            };
            if let Ok(Ok(tls)) = accepted {
                if tls.get_ref().1.alpn_protocol() == Some(b"h2") {
                    talk.http2(tls).await;
                } else {
                    talk.http1(tls).await;
                }
            }
        });
    }
}

/// One connection of a browser.
struct Talk {
    shared: Arc<Shared>,
    visitor: Visitor,
    seat: Arc<Seat>,
    stop: CancellationToken,
}

/// Lets a connection work until it ends, gets too old, has to make room, or the port closes.
macro_rules! drive {
    ($connection:expr, $seat:expr, $stop:expr) => {{
        let mut connection = pin!($connection);
        tokio::select! {
            _ = connection.as_mut() => return,
            () = sleep(LIFETIME) => {}
            () = $seat.given_away() => {}
            () = $stop.cancelled() => {}
        }
        connection.as_mut().graceful_shutdown();
        let moment = async {
            $seat.given_away().await;
            sleep(MOMENT).await;
        };
        tokio::select! {
            _ = connection => {}
            () = sleep(LAST) => {}
            () = moment => {}
        }
    }};
}

impl Talk {
    async fn http1(self, stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static) {
        let (shared, visitor, seat) = (self.shared, self.visitor, self.seat);
        let time = shared.options.header_time;
        let asked = seat.clone();
        let service = service_fn(move |request| {
            let (shared, seat) = (shared.clone(), asked.clone());
            async move { Ok::<_, Infallible>(pages::answer(&shared, &seat, visitor, request).await) }
        });
        // An idle connection ends after the same time.
        let connection = http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(time)
            .max_header_size(HEADERS_MAX)
            .serve_connection(TokioIo::new(stream), service);
        drive!(connection, seat, self.stop);
    }

    async fn http2(self, stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static) {
        let (shared, visitor, seat) = (self.shared, self.visitor, self.seat);
        let asked = seat.clone();
        let service = service_fn(move |request| {
            let (shared, seat) = (shared.clone(), asked.clone());
            async move { Ok::<_, Infallible>(pages::answer(&shared, &seat, visitor, request).await) }
        });
        let connection = http2::Builder::new(TokioExecutor::new())
            .timer(TokioTimer::new())
            .max_concurrent_streams(32)
            .keep_alive_interval(Duration::from_secs(20))
            .keep_alive_timeout(Duration::from_secs(10))
            .serve_connection(TokioIo::new(stream), service);
        drive!(connection, seat, self.stop);
    }
}
