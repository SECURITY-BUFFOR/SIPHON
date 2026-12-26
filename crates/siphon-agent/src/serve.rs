//! The ports the agent listens on, and the connections of the people who open its pages.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use hyper::server::conn::{http1, http2};
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use siphon_protocol::message::PortReport;
use siphon_protocol::state::Site;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{sleep, timeout};
use tokio_rustls::TlsAcceptor;
use tokio_util::sync::{CancellationToken, DropGuard};
use tokio_util::task::TaskTracker;
use uuid::Uuid;

use crate::Shared;
use crate::current::Current;
use crate::pages::{self, Visitor};
use crate::strangers;
use crate::tls::{ByHost, Certificates};

/// After this time a connection takes no more requests, and after `LAST` more it is cut.
const LIFETIME: Duration = Duration::from_secs(120);
const LAST: Duration = Duration::from_secs(60);
/// A port that could not be opened is tried again.
const RETRY: Duration = Duration::from_secs(5);

/// How many connections each address has, or each IPv6 network.
type Sources = Arc<Mutex<HashMap<IpAddr, usize>>>;

/// The place of one connection, free again when this is dropped.
struct Place {
    _place: OwnedSemaphorePermit,
    from: IpAddr,
    sources: Sources,
}

impl Place {
    /// `None` when this address has its share already, so there is always room for others.
    fn new(
        place: OwnedSemaphorePermit,
        from: IpAddr,
        sources: &Sources,
        most: usize,
    ) -> Option<Self> {
        let from = strangers::source(from);
        let mut counts = sources.lock().unwrap_or_else(PoisonError::into_inner);
        let count = counts.entry(from).or_default();
        if *count >= most {
            return None;
        }
        *count += 1;
        drop(counts);
        Some(Self {
            _place: place,
            from,
            sources: sources.clone(),
        })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut counts = self.sources.lock().unwrap_or_else(PoisonError::into_inner);
        if let Entry::Occupied(mut count) = counts.entry(self.from) {
            *count.get_mut() -= 1;
            if *count.get() == 0 {
                count.remove();
            }
        }
    }
}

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
    limit: Arc<Semaphore>,
    sources: Sources,
}

impl Listeners {
    pub fn new(shared: Arc<Shared>, connections: TaskTracker) -> Self {
        Self {
            limit: Arc::new(Semaphore::new(shared.options.connections)),
            sources: Sources::default(),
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
            limit: self.limit.clone(),
            sources: self.sources.clone(),
        };
        Ok(Port {
            certificates,
            accepting: tokio::spawn(accepting.run()),
            stop: stop.drop_guard(),
        })
    }
}

/// For IPv6 and IPv4, or for IPv4 alone where there is no IPv6.
async fn listen(port: u16) -> io::Result<TcpListener> {
    let everywhere = SocketAddr::from((Ipv6Addr::UNSPECIFIED, port));
    match TcpListener::bind(everywhere).await {
        Err(e) if matches!(e.raw_os_error(), Some(NO_IPV6 | NO_ADDRESS)) => {
            TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).await
        }
        result => result,
    }
}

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
    limit: Arc<Semaphore>,
    sources: Sources,
}

impl Accepting {
    async fn run(self) {
        let next = async || {
            let place = self.limit.clone().acquire_owned().await.ok()?;
            Some((self.listener.accept().await, place))
        };
        loop {
            let next = tokio::select! {
                next = next() => next,
                () = self.stop.cancelled() => return,
            };
            match next {
                Some((Ok((tcp, from)), place)) => self.answer(tcp, from.ip(), place),
                Some((Err(e), _)) => {
                    tracing::warn!("port {}: {e}", self.port);
                    // Such as too many open files; at once it would only happen again.
                    sleep(Duration::from_millis(100)).await;
                }
                None => return,
            }
        }
    }

    fn answer(&self, tcp: TcpStream, from: IpAddr, place: OwnedSemaphorePermit) {
        let most = (self.shared.options.connections / 2).max(1);
        let Some(place) = Place::new(place, from, &self.sources, most) else {
            return;
        };
        let _ = tcp.set_nodelay(true);
        let talk = Talk {
            shared: self.shared.clone(),
            visitor: Visitor {
                ip: from.to_canonical(),
                port: self.port,
            },
            stop: self.stop.clone(),
        };
        let acceptor = self.acceptor.clone();
        self.connections.spawn(async move {
            let _place = place;
            let Some(acceptor) = acceptor else {
                return talk.http1(tcp).await;
            };
            let time = talk.shared.options.header_time;
            if let Ok(Ok(tls)) = timeout(time, acceptor.accept(tcp)).await {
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
    stop: CancellationToken,
}

/// Lets a connection work until it ends, gets too old, or the port closes.
macro_rules! drive {
    ($connection:expr, $stop:expr) => {{
        let mut connection = pin!($connection);
        let finished = tokio::select! {
            _ = connection.as_mut() => true,
            () = sleep(LIFETIME) => false,
            () = $stop.cancelled() => false,
        };
        if !finished {
            connection.as_mut().graceful_shutdown();
            let _ = timeout(LAST, connection).await;
        }
    }};
}

impl Talk {
    async fn http1(self, stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static) {
        let (shared, visitor) = (self.shared, self.visitor);
        let time = shared.options.header_time;
        let service = service_fn(move |request| {
            let shared = shared.clone();
            async move { Ok::<_, Infallible>(pages::answer(&shared, visitor, request).await) }
        });
        // An idle connection ends after the same time.
        let connection = http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(time)
            .serve_connection(TokioIo::new(stream), service);
        drive!(connection, self.stop);
    }

    async fn http2(self, stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static) {
        let (shared, visitor) = (self.shared, self.visitor);
        let service = service_fn(move |request| {
            let shared = shared.clone();
            async move { Ok::<_, Infallible>(pages::answer(&shared, visitor, request).await) }
        });
        let connection = http2::Builder::new(TokioExecutor::new())
            .timer(TokioTimer::new())
            .max_concurrent_streams(32)
            .keep_alive_interval(Duration::from_secs(20))
            .keep_alive_timeout(Duration::from_secs(10))
            .serve_connection(TokioIo::new(stream), service);
        drive!(connection, self.stop);
    }
}
