//! Answers to the people who open the pages. Whoever has no valid link gets one and the same page
//! of the address they asked for, whatever the reason.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use bytes::Bytes;
use chrono::Utc;
use futures_util::stream;
use http::{HeaderMap, HeaderValue, Method, Request, Response, StatusCode, header};
use http_body_util::{BodyExt, LengthLimitError, Limited};
use hyper::body::Incoming;
use siphon_protocol::link::{self, Attached, Link};
use siphon_protocol::message::{Details, EventKind};
use siphon_protocol::rules::{self, Next, Step};
use siphon_protocol::state::{Campaign, Neutral, Person, Site, Stage};
use siphon_protocol::{seal, text};
use tokio::time::timeout;
use uuid::Uuid;

use crate::Shared;
use crate::current::{Content, Current, Page, Shown};
use crate::places::Seat;
use crate::store::{NewEvent, Reached};
use crate::template::{Pieces, Template};

const BODY_MAX: usize = 256 * 1024;
/// A form must arrive in this time.
const BODY_TIME: Duration = Duration::from_secs(60);
const REQUESTS_PER_MINUTE: u32 = 120;
const MINUTE: Duration = Duration::from_secs(60);
const USER_AGENT_MAX: usize = 500;

const NOT_FOUND: &str = "<!DOCTYPE html>\n<html lang=\"en\">\n<head><title>Not found</title></head>\n\
    <body><h1>Not found</h1></body>\n</html>\n";
const TOO_LARGE: &str = "<!DOCTYPE html>\n<html lang=\"en\">\n<head><title>Too large</title></head>\n\
    <body><h1>This is too large.</h1></body>\n</html>\n";
const LATER: &str = "<!DOCTYPE html>\n<html lang=\"en\">\n<head><title>One moment</title></head>\n\
    <body><h1>Please try again in a moment.</h1></body>\n</html>\n";

/// The files of a page are in it as `data:` addresses. Scripts that an operator put back can run,
/// but neither they nor a form can send what somebody types anywhere else, as in the preview. No
/// policy keeps a script from opening another site, so operators read it before they put it back.
const POLICY: &str = "default-src 'none'; img-src data:; media-src data:; font-src data:; \
    style-src 'unsafe-inline' data:; script-src 'unsafe-inline' data:; form-action 'self'; \
    base-uri 'none'; frame-ancestors 'none'";

/// At the end of every page. It tells once that somebody moved or typed, not what. Its address is
/// next to that of the page, so nothing personal is in it.
const SIGNAL: &str = "<script>(function(){\
    var kinds=[\"pointermove\",\"pointerdown\",\"keydown\",\"scroll\",\"touchstart\"];\
    function tell(event){\
    if(!event.isTrusted)return;\
    kinds.forEach(function(kind){removeEventListener(kind,tell,true)});\
    navigator.sendBeacon(\"activity.txt\")}\
    kinds.forEach(function(kind){addEventListener(kind,tell,{capture:true,passive:true})})\
    })()</script>";

/// One transparent dot.
const DOT: &[u8] = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff!\xf9\x04\x01\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x01D\0;";

/// The same for files: Word and Excel know this kind best.
const PNG_DOT: &[u8] = include_bytes!("dot.png");

type Answer = Response<Pieces>;

/// Where a request comes from and on which port it arrived.
#[derive(Clone, Copy, Debug)]
pub struct Visitor {
    pub ip: IpAddr,
    pub port: u16,
}

fn page(status: StatusCode, body: impl Into<Pieces>) -> Answer {
    let mut answer = Response::new(body.into());
    *answer.status_mut() = status;
    let headers = answer.headers_mut();
    for (name, value) in [
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        (header::CACHE_CONTROL, "no-store"),
        // The link is personal: other sites must not see it.
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        // The same for everybody: nobody can tell from it whether a link is a real one.
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::X_FRAME_OPTIONS, "DENY"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    headers.insert("x-robots-tag", HeaderValue::from_static("noindex"));
    answer
}

pub async fn answer(
    shared: &Arc<Shared>,
    seat: &Arc<Seat>,
    visitor: Visitor,
    request: Request<Incoming>,
) -> Answer {
    let Some(guest) = find(shared, visitor, &request) else {
        return neutral(shared, visitor, &request);
    };
    if !shared.visits.allow(guest.campaign.id, guest.person.id) {
        return page(StatusCode::TOO_MANY_REQUESTS, LATER);
    }
    shared.strangers.guest(visitor.ip, Instant::now());
    let answering = seat.answering();
    let answer = match (guest.asks_for(), guest.lets_in) {
        // Emails and the files in them are read anywhere, and it shows nothing.
        (Asked::Picture(picture), _) => guest.picture(shared, visitor, &request, picture).await,
        (_, Some(true)) => guest.answer(shared, visitor, request).await,
        (Asked::Signal, Some(false)) => Ok(neutral(shared, visitor, &request)),
        // What somebody types there is not even read.
        (_, Some(false)) => guest.refuse(shared, visitor, &request).await,
        (_, None) => return page(StatusCode::SERVICE_UNAVAILABLE, LATER),
    };
    let mut answer = answer.unwrap_or_else(|e| {
        // Nothing that was typed is in such an error.
        tracing::error!("a request failed: {e:#}");
        page(StatusCode::SERVICE_UNAVAILABLE, LATER)
    });
    answer.body_mut().keep(answering);
    answer
}

/// What everybody gets who may not see the pages.
fn neutral<B>(shared: &Shared, visitor: Visitor, request: &Request<B>) -> Answer {
    let not_found = || page(StatusCode::NOT_FOUND, NOT_FOUND);
    if *shared.stopped_here.borrow() {
        return not_found();
    }
    let current = shared.current();
    let site = site(&current, visitor, request);
    let link = link::parse_path(request.uri().path()).map(|link| link.token.hash());
    let given = match (site, &link) {
        (Some(site), Some(link)) => current.was_given(site, link),
        _ => None,
    };
    // People with a link of their own are not slowed down, also when it does not count now.
    if given != Some(true) {
        let now = Instant::now();
        let allowed = shared.strangers.allow(visitor.ip, now);
        if let (Some(site), Some(link), Some(false)) = (site, link, given)
            && shared.strangers.wrong_link(site.id, visitor.ip, link, now)
        {
            tracing::warn!("somebody is trying out links at {}", site.host);
            shared.changed();
        }
        if !allowed {
            return page(StatusCode::TOO_MANY_REQUESTS, LATER);
        }
    }
    let Some(site) = site else {
        return not_found();
    };
    if let Some(Neutral::Redirect { url }) = &site.neutral {
        return leave(request.method(), url).unwrap_or_else(|e| {
            tracing::error!("the neutral address of {} is damaged: {e:#}", site.host);
            not_found()
        });
    }
    match current.neutral(site.id) {
        None => not_found(),
        Some(Shown::Page(own)) => page(StatusCode::NOT_FOUND, own.fill(for_nobody)),
        // Whole as the operator wrote it, so nothing is added.
        Some(Shown::Answer {
            status,
            headers,
            body,
        }) => {
            let mut answer = Response::new(body.clone().into());
            *answer.status_mut() = *status;
            *answer.headers_mut() = headers.clone();
            answer
        }
    }
}

/// Placeholders that only make sense for somebody with a link are left out.
fn for_nobody(name: &str) -> Option<String> {
    let personal = name == text::MESSAGE || text::PERSON.contains(&name);
    personal.then(String::new)
}

fn see_other(to: &str) -> Result<Answer> {
    let mut answer = page(StatusCode::SEE_OTHER, "");
    let to = HeaderValue::from_str(to)?;
    answer.headers_mut().insert(header::LOCATION, to);
    Ok(answer)
}

/// Leads somebody to another site. After a form, browsers follow no redirect to one, because the
/// policy of the page lets forms go nowhere else; a page that moves on by itself is fine.
fn leave(method: &Method, to: &str) -> Result<Answer> {
    if method != Method::POST {
        return see_other(to);
    }
    let mut answer = page(StatusCode::OK, "");
    let to = HeaderValue::from_str(&format!("0; url={to}"))?;
    answer.headers_mut().insert(header::REFRESH, to);
    Ok(answer)
}

/// The web address that somebody asks for.
fn site<'a, B>(current: &'a Current, visitor: Visitor, request: &Request<B>) -> Option<&'a Site> {
    let host = host(request)?;
    let mut sites = current.state.as_ref()?.sites.iter();
    sites.find(|s| s.port == visitor.port && s.host.eq_ignore_ascii_case(&host))
}

/// The name a browser asks for, as it is written in a state.
fn host<B>(request: &Request<B>) -> Option<String> {
    let named = match request.uri().authority() {
        Some(authority) => authority.as_str(),
        None => request.headers().get(header::HOST)?.to_str().ok()?,
    };
    let name = named.rsplit_once(':').map_or(named, |(name, _)| name);
    let name = name.strip_suffix('.').unwrap_or(name);
    Some(name.to_ascii_lowercase())
}

/// Somebody with a valid link, at a time when it counts.
struct Guest {
    link: Link,
    /// Where the pages can tell that somebody is active.
    signal: String,
    campaign: Campaign,
    content: Arc<Content>,
    person: Person,
    /// Whether they may open the pages from where they are; `None` when that is not known yet.
    lets_in: Option<bool>,
}

fn find<B>(shared: &Shared, visitor: Visitor, request: &Request<B>) -> Option<Guest> {
    if *shared.stopped_here.borrow()
        || !matches!(*request.method(), Method::GET | Method::HEAD | Method::POST)
    {
        return None;
    }
    let link = link::parse_path(request.uri().path())?;
    let current: Arc<Current> = shared.current();
    let state = current.state.as_ref()?;
    let site = site(&current, visitor, request)?;
    let (token, now) = (link.token.hash(), Utc::now());
    let campaigns = state.campaigns.iter().filter(|c| c.site == site.id);
    let mut guests = campaigns.filter_map(|c| {
        let content = current.content(c.id)?;
        let person = content.people.get(&token)?;
        // Links for trying the pages out work before the first day as well.
        let open = c.serve && now < c.until && (now >= c.from || person.test);
        open.then(|| (c.clone(), content.clone(), person.clone()))
    });
    let (campaign, content, person) = guests.next()?;
    let lets_in = match person.test {
        true => Some(true),
        false => current.lets_in(&campaign, visitor.ip),
    };
    // Browsers compare it exactly, and some mail systems change the letters of a link.
    let typed = request.uri().path().split('/').nth(1)?;
    Some(Guest {
        signal: link::url(
            site.tls.is_some(),
            &site.host,
            site.port,
            &typed,
            link::ACTIVITY,
        ),
        link,
        campaign,
        content,
        person,
        lets_in,
    })
}

/// What a link is about, apart from the pages.
enum Asked {
    Picture(Dot),
    /// Somebody is active on a page.
    Signal,
    Page,
}

/// A picture that nobody sees, with what it tells.
struct Dot {
    data: &'static [u8],
    kind: &'static str,
    tells: (EventKind, Uuid),
}

/// Where somebody is: the page to which their last form led them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Page(usize),
    /// Somewhere else, after the last page.
    Away,
}

impl Guest {
    fn lead_to(&self, place: Place, method: &Method) -> Result<Answer> {
        match (place, &self.campaign.redirect) {
            (Place::Away, Some(url)) => leave(method, url),
            (Place::Away, None) => bail!("the campaign ends on its last page"),
            (Place::Page(number), _) => {
                let slug = &self.page(number)?.stage.slug;
                see_other(&format!("/{}/{slug}", self.link.token))
            }
        }
    }

    fn asks_for(&self) -> Asked {
        let slug = self.link.slug.as_deref().unwrap_or_default();
        match (slug, Attached::parse(slug)) {
            (link::ACTIVITY, _) => Asked::Signal,
            (link::PICTURE, _) => Asked::Picture(Dot {
                data: DOT,
                kind: "image/gif",
                tells: (EventKind::Opened, self.campaign.id),
            }),
            (_, Some(Attached::Picture(id))) => Asked::Picture(Dot {
                data: PNG_DOT,
                kind: "image/png",
                tells: (EventKind::AttachmentOpened, id),
            }),
            _ => Asked::Page,
        }
    }

    /// What somebody did to get here, if it was not the link in the email.
    fn way(&self) -> Option<(EventKind, Uuid)> {
        let slug = self.link.slug.as_deref()?;
        if slug == link::CODE {
            return Some((EventKind::Scanned, self.campaign.id));
        }
        match Attached::parse(slug)? {
            Attached::Link(id) => Some((EventKind::AttachmentFollowed, id)),
            Attached::Code(id) => Some((EventKind::Scanned, id)),
            Attached::Picture(_) => None,
        }
    }

    /// Where somebody is, and whether they got to the end, now or before.
    fn reached(&self, shared: &Shared) -> (Place, bool) {
        let reached = shared.store.reached(self.campaign.id, self.person.id);
        let here = reached.map_or(Place::Page(0), |r| self.place(r.stage));
        (here, reached.is_some_and(|r| r.finished))
    }

    /// Whether the link shows only the end any more.
    fn is_closed(&self, finished: bool) -> bool {
        finished && self.campaign.close_links && !self.person.test
    }

    fn page(&self, number: usize) -> Result<&Page> {
        let page = self.content.stages.get(number);
        page.ok_or_else(|| anyhow!("the campaign has no pages"))
    }

    fn number_of(&self, fits: impl Fn(&Stage) -> bool) -> Option<usize> {
        self.content.stages.iter().position(|p| fits(&p.stage))
    }

    fn last(&self) -> usize {
        self.content.stages.len().saturating_sub(1)
    }

    fn end(&self) -> Place {
        match self.campaign.redirect {
            Some(_) => Place::Away,
            None => Place::Page(self.last()),
        }
    }

    /// The place with this id in the store. An end somewhere else has the campaign's own id.
    fn place(&self, id: Uuid) -> Place {
        if id == self.campaign.id {
            return self.end();
        }
        Place::Page(self.number_of(|s| s.id == id).unwrap_or(0))
    }

    fn id_of(&self, place: Place) -> Result<Uuid> {
        Ok(match place {
            Place::Away => self.campaign.id,
            Place::Page(number) => self.page(number)?.stage.id,
        })
    }

    /// Whether the form of the page `from` brought somebody to the end by leading them `to` there.
    /// Not yet if there is still something to fill in.
    fn is_over(&self, from: usize, to: Place) -> bool {
        let last = self.last();
        let empty = |page: &Page| page.stage.fields.is_empty();
        match to {
            Place::Away => true,
            Place::Page(number) => {
                number == last && (from == last || self.page(last).is_ok_and(empty))
            }
        }
    }

    /// A page as this person sees it.
    fn show(&self, template: &Template, message: Option<&str>) -> Answer {
        let body = template.fill(|name| match name {
            text::MESSAGE => message.map(String::from),
            // What is not known of somebody is left out.
            _ => {
                let known = self.person.values.get(name).cloned();
                known.or_else(|| text::PERSON.contains(&name).then(String::new))
            }
        });
        let mut answer = page(StatusCode::OK, body.and(SIGNAL));
        // The token has only letters and digits, and the host was checked when it was typed.
        let policy = format!("{POLICY}; connect-src {}", self.signal);
        if let Ok(policy) = HeaderValue::from_str(&policy) {
            let headers = answer.headers_mut();
            headers.insert(header::CONTENT_SECURITY_POLICY, policy);
        }
        answer
    }

    async fn answer(
        self,
        shared: &Arc<Shared>,
        visitor: Visitor,
        request: Request<Incoming>,
    ) -> Result<Answer> {
        let (here, finished) = self.reached(shared);
        let details = details(visitor, &request);
        let method = request.method().clone();
        let slug = self.link.slug.as_deref();
        if slug == Some(link::ACTIVITY) && method == Method::POST {
            let what = (EventKind::Active, self.id_of(here)?);
            self.note(shared, &[what], None, details).await?;
            let mut answer = page(StatusCode::NO_CONTENT, "");
            answer.headers_mut().remove(header::CONTENT_TYPE);
            return Ok(answer);
        }
        if let Some(way) = self.way()
            && self.is_visit(&method)
        {
            self.note(shared, &[way], None, details.clone()).await?;
        }
        let asked = self.number_of(|s| Some(s.slug.as_str()) == slug);
        if self.is_closed(finished) {
            return self.show_the_end(shared, asked, &method, details).await;
        }
        let Some(asked) = asked else {
            return self.lead_to(here, &method);
        };

        if method == Method::POST {
            let (head, body) = request.into_parts();
            let body = Limited::new(body, BODY_MAX).collect();
            let body = match timeout(BODY_TIME, body).await {
                Ok(Ok(body)) => body.to_bytes(),
                Ok(Err(e)) if e.is::<LengthLimitError>() => {
                    return Ok(page(StatusCode::PAYLOAD_TOO_LARGE, TOO_LARGE));
                }
                Ok(Err(_)) | Err(_) => return Ok(page(StatusCode::BAD_REQUEST, LATER)),
            };
            // A slow form can take a minute, and somebody may have stopped everything meanwhile, or
            // changed who may open the pages.
            let head = Request::from_parts(head, ());
            let Some(now) = find(shared, visitor, &head) else {
                return Ok(neutral(shared, visitor, &head));
            };
            match now.lets_in {
                Some(true) => {}
                Some(false) => return self.refuse(shared, visitor, &head).await,
                None => return Ok(page(StatusCode::SERVICE_UNAVAILABLE, LATER)),
            }
            // They themselves may have got further meanwhile, in another window.
            let (here, finished) = self.reached(shared);
            if now.is_closed(finished) {
                return now.lead_to(now.end(), &Method::POST);
            }
            let number = asked;
            let asked = self.page(number)?;
            let answers = read_form(head.headers(), body).await;
            let answers = rules::asked_for(&asked.stage.fields, answers);
            // Kept also when it comes too early: it is what somebody really typed.
            let steps: Vec<Step<'_>> = self.content.stages.iter().map(step).collect();
            let redirect = self.campaign.redirect.as_deref();
            let (there, message) = match rules::next(
                &steps,
                redirect,
                asked.stage.id,
                &answers,
                &self.person.values,
            ) {
                Some(Next::Stage(id)) => (self.place(id), None),
                Some(Next::Redirect(_)) => (Place::Away, None),
                Some(Next::AskAgain(message)) => (here, Some(message)),
                None => bail!("the campaign has no such page"),
            };
            let (stage, reaches) = (asked.stage.id, self.id_of(there)?);
            let ends = message.is_none() && self.is_over(number, there);
            let mut what = vec![(EventKind::Submitted, stage)];
            if message.is_some() {
                what.push((EventKind::AskedAgain, stage));
            }
            if ends && !finished {
                what.push((EventKind::Finished, reaches));
            }
            let reached = Reached {
                stage: reaches,
                finished: ends,
            };
            let reached = (there != here || ends).then_some(reached);
            let details = Details {
                // Of somebody who only tries the pages out, never a value.
                fields: rules::kept(&asked.stage.fields, &answers, !self.person.test),
                ..details
            };
            self.note(shared, &what, reached, details).await?;
            return match message {
                Some(_) => Ok(self.show(asked.again.as_ref().unwrap_or(&asked.page), message)),
                None => self.lead_to(there, &Method::POST),
            };
        }
        if Place::Page(asked) > here {
            return self.lead_to(here, &method);
        }
        let asked = self.page(asked)?;
        if self.is_visit(&method) {
            let what = (EventKind::Visited, asked.stage.id);
            self.note(shared, &[what], None, details).await?;
        }
        Ok(self.show(&asked.page, None))
    }

    /// Mail gateways ask only for the head of a page, to see where a link leads. That is noted, too,
    /// but not for whoever tries the pages out.
    fn is_visit(&self, method: &Method) -> bool {
        method == Method::GET || (method == Method::HEAD && !self.person.test)
    }

    /// What a link shows after the end. What somebody sends with it is not even read.
    async fn show_the_end(
        &self,
        shared: &Arc<Shared>,
        asked: Option<usize>,
        method: &Method,
        details: Details,
    ) -> Result<Answer> {
        let end = self.end();
        let there = asked.map(Place::Page) == Some(end) && method != Method::POST;
        // Who is sent to the page at the end asks for it next.
        if self.is_visit(method) && (there || end == Place::Away) {
            let what = (EventKind::Visited, self.id_of(end)?);
            self.note(shared, &[what], None, details).await?;
        }
        match end {
            Place::Page(number) if there => Ok(self.show(&self.page(number)?.page, None)),
            _ => self.lead_to(end, method),
        }
    }

    /// The invisible picture in an email or a file.
    async fn picture<B>(
        &self,
        shared: &Arc<Shared>,
        visitor: Visitor,
        request: &Request<B>,
        picture: Dot,
    ) -> Result<Answer> {
        if request.method() == Method::POST {
            return Ok(neutral(shared, visitor, request));
        }
        if request.method() == Method::GET {
            let details = details(visitor, request);
            self.note(shared, &[picture.tells], None, details).await?;
        }
        let mut answer = page(StatusCode::OK, picture.data);
        let kind = HeaderValue::from_static(picture.kind);
        answer.headers_mut().insert(header::CONTENT_TYPE, kind);
        Ok(answer)
    }

    /// Notes who tried it, and answers as if there were no such link.
    async fn refuse<B>(
        &self,
        shared: &Arc<Shared>,
        visitor: Visitor,
        request: &Request<B>,
    ) -> Result<Answer> {
        if request.method() != Method::HEAD {
            let slug = self.link.slug.as_deref();
            let asked = self.number_of(|s| Some(s.slug.as_str()) == slug);
            let refused = (EventKind::Refused, self.page(asked.unwrap_or(0))?.stage.id);
            let way = self.way().filter(|_| self.is_visit(request.method()));
            let what: Vec<_> = way.into_iter().chain([refused]).collect();
            let details = details(visitor, request);
            self.note(shared, &what, None, details).await?;
        }
        Ok(neutral(shared, visitor, request))
    }

    /// Returns when it is safely on the disk: things that happened at one moment, each with the page
    /// it was on. What was typed belongs to the first.
    async fn note(
        &self,
        shared: &Arc<Shared>,
        what: &[(EventKind, Uuid)],
        reaches: Option<Reached>,
        mut details: Details,
    ) -> Result<()> {
        let mut events = Vec::with_capacity(what.len());
        for (kind, stage) in what {
            let id = Uuid::new_v4();
            let text = serde_json::to_vec(&details)?;
            events.push(NewEvent {
                id,
                engagement: self.campaign.engagement,
                campaign: self.campaign.id,
                person: self.person.id,
                test: self.person.test,
                kind: *kind,
                stage: *stage,
                at: Utc::now(),
                sealed: seal::seal(&self.campaign.public_key, id.as_bytes(), &text)?,
                reaches,
            });
            details.fields.clear();
        }
        shared.keep(events).await
    }
}

/// Who asks, without anything they typed.
fn details<B>(visitor: Visitor, request: &Request<B>) -> Details {
    let user_agent = request.headers().get(header::USER_AGENT);
    let user_agent = user_agent.map(|a| String::from_utf8_lossy(a.as_bytes()));
    Details {
        ip: visitor.ip.to_string(),
        user_agent: user_agent
            .unwrap_or_default()
            .chars()
            .take(USER_AGENT_MAX)
            .collect(),
        fields: Vec::new(),
        head: request.method() == Method::HEAD,
    }
}

fn step(page: &Page) -> Step<'_> {
    Step {
        id: page.stage.id,
        rules: &page.stage.rules,
    }
}

/// Names and values of a form. Of files only their names are read.
async fn read_form(headers: &HeaderMap, body: Bytes) -> Vec<(String, String)> {
    let kind = headers.get(header::CONTENT_TYPE);
    let kind = kind.and_then(|k| k.to_str().ok()).unwrap_or_default();
    let Ok(boundary) = multer::parse_boundary(kind) else {
        return form_urlencoded::parse(&body).into_owned().collect();
    };
    let body = stream::iter([Ok::<_, std::io::Error>(body)]);
    let mut parts = multer::Multipart::new(body, boundary);
    let mut fields = Vec::new();
    while let Ok(Some(part)) = parts.next_field().await {
        let Some(name) = part.name().map(String::from) else {
            continue;
        };
        let value = match part.file_name().map(String::from) {
            Some(file) => file,
            None => part.text().await.unwrap_or_default(),
        };
        fields.push((name, value));
    }
    fields
}

/// Counts the requests with each link.
#[derive(Default)]
pub struct Visits(Mutex<HashMap<(Uuid, Uuid), (Instant, u32)>>);

/// From this many links on, old counts are thrown away.
const TIDY: usize = 10_000;

impl Visits {
    /// Whether this person may open something once more in this minute.
    fn allow(&self, campaign: Uuid, person: Uuid) -> bool {
        let now = Instant::now();
        let mut visits = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if visits.len() >= TIDY {
            visits.retain(|_, (start, _)| now - *start < MINUTE);
        }
        let (start, count) = visits.entry((campaign, person)).or_insert((now, 0));
        if now - *start >= MINUTE {
            (*start, *count) = (now, 0);
        }
        *count += 1;
        *count <= REQUESTS_PER_MINUTE
    }
}
