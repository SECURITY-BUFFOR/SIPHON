//! Parts of pages, emails and attachments that somebody keeps to use them again: those of a company in all its
//! scenarios, those of the library everywhere.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};
use siphon_db::blocks::{BlockRow, Kept, NewBlock};
use uuid::Uuid;

use crate::audit::{self, Event, Subject};
use crate::files;
use crate::input::{Input, NAME_MAX};
use crate::library::{self, Place};
use crate::page_files::{self, Owner};
use crate::pages::{self, Files};
use crate::scenarios::{aside, slug_of};
use crate::{ApiError, AppContext, attachments};

/// For a company, and for the library.
const BLOCKS_MAX: i64 = 100;
const HTML_KB: usize = 200;

/// What a block is a part of. Each has things that the others know nothing about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum For {
    Page,
    Email,
    /// An attachment that somebody designs here. Its pictures are files of its email.
    File,
}

impl For {
    const ALL: [Self; 3] = [Self::Page, Self::Email, Self::File];

    pub fn name(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Email => "email",
            Self::File => "file",
        }
    }

    /// The files that a part needs.
    fn needs(self, html: &str, files: &Files) -> BTreeSet<String> {
        match self {
            Self::Page => pages::needs(html, files).used,
            Self::Email => pages::needs_of_email(html, files).used,
            Self::File => attachments::pictures_in(html),
        }
    }
}

/// The page or the email that a block comes from or goes to.
pub(crate) struct Around {
    pub of: Owner,
    /// As it is saved.
    pub html: String,
}

fn to_json(b: &BlockRow, can_change: bool) -> Value {
    json!({
        "id": b.id,
        "name": b.name,
        "tag": b.tag,
        "library": b.company_id.is_none(),
        "can_change": can_change,
    })
}

/// Whoever changes a scenario changes the blocks of its company. Those of the library are for its
/// editors, wherever they are used.
async fn can_change_library(ctx: &AppContext, place: &Place) -> Result<bool, ApiError> {
    match place {
        Place::Library(access) => Ok(access.can_change),
        Place::Company(_) => Ok(library::access(ctx, place.caller()).await?.can_change),
    }
}

/// `kind` is "page", "email" or "file".
pub async fn list(ctx: &AppContext, place: &Place, kind: &str) -> Result<Vec<Value>, ApiError> {
    place.require_change()?;
    if !For::ALL.iter().any(|known| known.name() == kind) {
        return Err(ApiError::field("for", "Choose one of: page, email, file."));
    }
    let editor = can_change_library(ctx, place).await?;
    let rows = siphon_db::blocks::list(&ctx.db.pool, place.company_id(), kind).await?;
    let blocks = rows
        .iter()
        .map(|b| to_json(b, b.company_id.is_some() || editor));
    Ok(blocks.collect())
}

async fn get(ctx: &AppContext, place: &Place, id: Uuid) -> Result<BlockRow, ApiError> {
    place.require_change()?;
    let row = siphon_db::blocks::get(&ctx.db.pool, place.company_id(), id).await?;
    row.ok_or_else(ApiError::not_found)
}

/// One that the caller may rename and remove.
async fn mine(ctx: &AppContext, place: &Place, id: Uuid) -> Result<BlockRow, ApiError> {
    let block = get(ctx, place, id).await?;
    if block.company_id.is_none() && !can_change_library(ctx, place).await? {
        return Err(ApiError::permission_denied(
            "Only library editors change the blocks of the library.",
        ));
    }
    Ok(block)
}

fn read_name(input: &mut Input) -> String {
    let mut name = String::new();
    input.text("name", NAME_MAX, &mut name);
    if name.is_empty() {
        input.error("name", "Enter a name.");
    }
    name
}

fn done(kept: Kept) -> Result<BlockRow, ApiError> {
    match kept {
        Kept::Done(row) => Ok(row),
        Kept::Named => Err(ApiError::field(
            "name",
            "There is a block with this name already. Choose another name.",
        )),
        Kept::Gone => Err(ApiError::not_found()),
        Kept::TooMany => Err(ApiError::bad_request(format!(
            "A company can have up to {BLOCKS_MAX} blocks, and so can the library. Remove one \
             that nobody needs."
        ))),
    }
}

/// The kind of the element in a block, behind the `<style>` in front of it.
fn tag_of(html: &str) -> Option<String> {
    let html = html.trim_start();
    let own = match html.strip_prefix("<style>") {
        Some(rest) => rest.split_once("</style>")?.1.trim_start(),
        None => html,
    };
    let name = own.strip_prefix('<')?;
    let end = name.find(|c: char| c.is_whitespace() || matches!(c, '>' | '/'))?;
    let name = &name[..end];
    let is_name = name.len() <= 50 && name.starts_with(|c: char| c.is_ascii_alphabetic());
    is_name.then(|| name.to_ascii_lowercase())
}

async fn record(ctx: &AppContext, event: Event, place: &Place, b: &BlockRow, mut details: Value) {
    if b.company_id.is_some() {
        place.note(&mut details);
    } else {
        details["library"] = json!(true);
    }
    let subject = Subject::new("block", b.id, &b.name);
    audit::record(
        ctx,
        event,
        Some(&place.caller().user),
        Some(subject),
        details,
    )
    .await;
}

/// `{name, html}`: keeps a part with the files that it uses. In `html` there is one element, and
/// in front of it a `<style>` when it needs one.
pub(crate) async fn keep(
    ctx: &AppContext,
    place: &Place,
    from: Around,
    kind: For,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    place.require_change()?;
    let mut input = Input::new(body);
    let name = read_name(&mut input);
    let html: String = input.json("html", "This must be text.").unwrap_or_default();
    if html.len() > HTML_KB * 1024 {
        let text = format!("A block can have up to {HTML_KB} KB of HTML. Keep a smaller part.");
        input.error("html", text);
    }
    input.finish()?;
    let html = aside(move || pages::without_scripts(&html)).await??.html;
    let nothing = || ApiError::field("html", "There is nothing to keep.");
    let tag = tag_of(&html).ok_or_else(nothing)?;
    let all = page_files::read_all(ctx, from.of).await?;
    let (html, used) = aside(move || {
        let needs = kind.needs(&html, &all);
        let used = all.into_iter().filter(|(path, _)| needs.contains(path));
        let used: Files = used.collect();
        (html, used)
    })
    .await?;
    let stored = page_files::store(ctx, place, &used).await?;
    let new = NewBlock {
        company_id: place.company_id(),
        created_by: place.caller().id(),
        kind: kind.name(),
        name: &name,
        tag: &tag,
        html: &html,
    };
    let kept = siphon_db::blocks::insert(&ctx.db.pool, &new, &stored, BLOCKS_MAX).await;
    let block = match kept.map_err(ApiError::from).and_then(done) {
        Ok(block) => block,
        Err(e) => {
            page_files::drop_stored(ctx, &stored).await;
            return Err(e);
        }
    };
    let details = json!({"files": stored.len()});
    record(ctx, Event::BlockCreated, place, &block, details).await;
    Ok(to_json(&block, true))
}

/// A block as it comes into a page.
pub(crate) struct Brought {
    pub name: String,
    pub html: String,
    /// How many files the page got.
    pub files: usize,
}

/// Copies the files of a block to a page. Its HTML comes back, with the addresses that they have
/// there: whoever writes the page puts it in.
pub(crate) async fn bring(
    ctx: &AppContext,
    place: &Place,
    to: Around,
    kinds: &[For],
    id: Uuid,
) -> Result<Brought, ApiError> {
    let block = get(ctx, place, id).await?;
    if !kinds.iter().any(|kind| kind.name() == block.kind) {
        return Err(ApiError::not_found());
    }
    let html = siphon_db::blocks::html(&ctx.db.pool, id).await?;
    let html = html.ok_or_else(ApiError::not_found)?;
    let own = page_files::contents(ctx, Owner::Block(id)).await?;
    let there = page_files::contents(ctx, to.of).await?;
    // Another file with the name of one of them: then all go into a folder, as they stand to each
    // other.
    let slug = slug_of(&block.name);
    let folders = (0..).map(|n| match n {
        0 => String::new(),
        1 => format!("{slug}/"),
        n => format!("{slug}-{n}/"),
    });
    let fits = |folder: &String| {
        own.iter().all(|(path, sum)| {
            there
                .get(&format!("{folder}{path}"))
                .is_none_or(|s| s == sum)
        })
    };
    let folder = folders.into_iter().find(fits).unwrap_or_default();
    let mut files = page_files::read_all(ctx, Owner::Block(id)).await?;
    let html = if folder.is_empty() {
        html
    } else {
        let paths: Vec<String> = own.into_keys().collect();
        let folder = folder.clone();
        let moved =
            move || pages::into_folder(&html, &folder, |path| paths.iter().any(|p| p == path));
        aside(moved).await??
    };
    files = files
        .into_iter()
        .map(|(path, file)| (format!("{folder}{path}"), file))
        .filter(|(path, _)| !there.contains_key(path))
        .collect();
    let count = files.len();
    if count > 0 {
        let with = format!("{}{html}", to.html);
        page_files::add(ctx, place, to.of, with, files).await?;
    }
    Ok(Brought {
        name: block.name,
        html,
        files: count,
    })
}

/// `{name}`.
pub async fn rename(
    ctx: &AppContext,
    place: &Place,
    id: Uuid,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    mine(ctx, place, id).await?;
    let mut input = Input::new(body);
    let name = read_name(&mut input);
    input.finish()?;
    let renamed = siphon_db::blocks::rename(&ctx.db.pool, id, &name).await?;
    let block = done(renamed)?;
    let details = json!({"changed": ["name"]});
    record(ctx, Event::BlockUpdated, place, &block, details).await;
    Ok(to_json(&block, true))
}

pub async fn delete(ctx: &AppContext, place: &Place, id: Uuid) -> Result<(), ApiError> {
    let block = mine(ctx, place, id).await?;
    let keys = siphon_db::blocks::delete(&ctx.db.pool, id).await?;
    files::remove_content(ctx, &keys.ok_or_else(ApiError::not_found)?).await;
    record(ctx, Event::BlockDeleted, place, &block, json!({})).await;
    Ok(())
}
