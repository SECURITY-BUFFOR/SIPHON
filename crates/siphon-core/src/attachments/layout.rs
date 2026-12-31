//! Where everything stands on the pages, for files that know nothing but places: PDF,
//! PowerPoint, Excel and drawings.

use std::collections::VecDeque;

use siphon_db::emails::Paper;

use super::design::model::{
    Align, Block, Frame, Group, Look, Page, Picture, Rule, Share, Text, Upright,
};
use super::design::style::{Edge, Length};
use super::design::{margin, size};
use super::fonts::font;

/// A place on a page, in points from its upper left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Place {
    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }
}

/// Words of the same look.
#[derive(Clone, Debug)]
pub struct Piece<'d> {
    pub x: f64,
    pub width: f64,
    pub text: String,
    pub look: &'d Look,
}

#[derive(Clone, Debug)]
pub struct Line<'d> {
    /// The line on which its letters stand.
    pub base: f64,
    pub top: f64,
    pub height: f64,
    pub pieces: Vec<Piece<'d>>,
    /// The next line begins here because somebody wanted that.
    pub ends: bool,
}

/// Lines of one paragraph below each other.
#[derive(Clone, Debug)]
pub struct Lines<'d> {
    pub text: &'d Text,
    pub list: Vec<Line<'d>>,
    /// Its first line is among them.
    pub begins: bool,
    /// Where they stand, and how much room they have there.
    pub room: (f64, f64),
    /// All of it leads there.
    pub link: Option<&'d str>,
}

#[derive(Clone, Debug)]
pub enum What<'d> {
    /// `joined`: its lines stand on its edges and not inside of them.
    Shape {
        frame: &'d Frame,
        joined: bool,
        link: Option<&'d str>,
    },
    Picture(&'d Picture),
    Rule(Edge),
    Text(Lines<'d>),
}

#[derive(Clone, Debug)]
pub struct Item<'d> {
    pub place: Place,
    pub what: What<'d>,
    /// It stands at a place of its own.
    pub free: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Sheet<'d> {
    pub items: Vec<Item<'d>>,
    pub height: f64,
}

/// A frame that is not closed yet, with its parts on the pages: each has its number there, and
/// where it begins.
struct Open<'d> {
    frame: &'d Frame,
    joined: bool,
    link: Option<&'d str>,
    x: f64,
    width: f64,
    parts: Vec<(usize, usize, f64)>,
}

/// Something at a side, with text beside it.
struct Beside {
    is_left: bool,
    /// Where the text begins or ends.
    edge: f64,
    until: f64,
}

struct Flow<'d> {
    sheets: Vec<Vec<Item<'d>>>,
    /// The page on which it goes on, and how far down.
    at: usize,
    y: f64,
    top: f64,
    /// Infinite when nothing goes on on another page.
    bottom: f64,
    beside: Vec<Beside>,
    open: Vec<Open<'d>>,
    link: Option<&'d str>,
    free: bool,
    room_for: RoomFor,
}

/// Programs that break lines themselves need a little more room than the letters take.
#[derive(Clone, Copy)]
pub struct RoomFor {
    /// Each word is taken for so much wider.
    pub words: f64,
    /// A line is at least so high, for the size of its text.
    pub line: f64,
}

impl RoomFor {
    pub const LETTERS: Self = Self {
        words: 1.0,
        line: 0.0,
    };
    pub const CELLS: Self = Self {
        words: 1.04,
        line: 1.37,
    };
}

/// Letters that belong together, or a blank.
struct Word<'d> {
    text: String,
    width: f64,
    look: &'d Look,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Letters,
    Blank,
    End,
}

impl<'d> Word<'d> {
    /// As much of it as there is room for, and the rest. `least`: one letter goes there always.
    fn split(self, room: f64, least: bool, scale: f64) -> (Option<Self>, Option<Self>) {
        let mut wide = 0.0;
        let mut end = self.text.len();
        for (at, c) in self.text.char_indices() {
            let own = width_of(c.encode_utf8(&mut [0; 4]), self.look) * scale;
            if wide + own > room && !(least && at == 0) {
                end = at;
                break;
            }
            wide += own;
        }
        let (part, more) = self.text.split_at(end);
        let of = |text: &str, width: f64| {
            (!text.is_empty()).then(|| Self {
                text: text.into(),
                width: width.max(0.0),
                look: self.look,
                kind: self.kind,
            })
        };
        (of(part, wide), of(more, self.width - wide))
    }
}

/// Longer ones are stored in parts, so that nobody has to go through all of it for each line.
const WORD_MAX: usize = 200;

fn width_of(text: &str, look: &Look) -> f64 {
    font(look.font, look.bold, look.italic).width(text, look.size)
}

fn words(text: &Text) -> Vec<Word<'_>> {
    let mut words: Vec<Word<'_>> = Vec::new();
    for run in &text.runs {
        if run.text == "\n" {
            words.push(Word {
                text: String::new(),
                width: 0.0,
                look: &run.look,
                kind: Kind::End,
            });
            continue;
        }
        let mut last = None;
        for c in run.text.chars() {
            let kind = if c == ' ' { Kind::Blank } else { Kind::Letters };
            if last != Some(kind) {
                words.push(Word {
                    text: String::new(),
                    width: 0.0,
                    look: &run.look,
                    kind,
                });
                last = Some(kind);
            }
            if let Some(word) = words.last_mut() {
                word.text.push(c);
            }
            let is_long = words.last().is_some_and(|word| word.text.len() >= WORD_MAX);
            // A line may end behind it.
            if c == '-' || is_long {
                last = None;
            }
        }
    }
    for word in &mut words {
        word.width = width_of(&word.text, word.look);
    }
    words
}

/// How far a line goes up and down from its letters.
fn heights(look: &Look, line: f64) -> (f64, f64) {
    let (up, down) = font(look.font, look.bold, look.italic).heights();
    let (up, down) = (up * look.size, down * look.size);
    let more = (line * look.size - up - down) / 2.0;
    (up + more, down + more)
}

/// The width that a block has when nothing makes it narrower. `scale`: words are so much wider.
fn widest(block: &Block, scale: f64) -> f64 {
    match block {
        Block::Text(text) => {
            let (mut most, mut now) = (0.0_f64, 0.0);
            for word in words(text) {
                match word.kind {
                    Kind::End => now = 0.0,
                    _ => now += word.width,
                }
                most = most.max(now);
            }
            most * scale + text.margin.left + text.margin.right + 0.5
        }
        Block::Picture(p) => {
            let (width, _) = size_of(p, f64::INFINITY);
            width + p.margin.left + p.margin.right
        }
        Block::Rule(_) => 0.0,
        Block::Side(block, _) => widest(block, scale),
        Block::Group(g) => {
            let own = match g.width {
                Some(Length::Points(width)) => width,
                _ => wanted(g, scale),
            };
            own + g.margin.left + g.margin.right
        }
    }
}

/// How wide a group is when each of its columns has the room that it needs.
fn wanted(g: &Group, scale: f64) -> f64 {
    let columns = g.columns.iter().map(|share| match share {
        Share::Fixed(Length::Points(width)) => *width,
        _ => 0.0,
    });
    let mut columns: Vec<f64> = columns.collect();
    for row in &g.rows {
        let mut at = 0;
        for cell in &row.cells {
            let inside = cell.blocks.iter().map(|block| widest(block, scale));
            let inside = inside.fold(0.0, f64::max);
            let (_, side) = inset(&cell.frame, g.joined);
            let whole = inside + cell.padding.left + cell.padding.right + side;
            let end = (at + cell.span).min(columns.len());
            let has: f64 = columns[at.min(end)..end].iter().sum();
            if whole > has
                && let Some(last) = columns[at.min(end)..end].last_mut()
            {
                *last += whole - has;
            }
            at = end;
        }
    }
    columns.iter().sum::<f64>() + g.gap * (columns.len().max(1) - 1) as f64
}

/// The room that the lines around a cell take: up and down together, and to both sides.
fn inset(frame: &Frame, joined: bool) -> (f64, f64) {
    if joined {
        return (0.0, 0.0);
    }
    let [top, right, bottom, left] = frame.edges.map(|edge| edge.width);
    (top + bottom, left + right)
}

/// The size of a picture where there is so much room.
pub fn size_of(p: &Picture, room: f64) -> (f64, f64) {
    let own = match (p.width, p.height) {
        (Some(Length::Part(_)), _) if room.is_infinite() => p.natural,
        (Some(width), _) => width.of(room),
        (None, Some(height)) => height / p.ratio,
        (None, None) => p.natural,
    };
    let width = own.min(room).max(1.0);
    (width, width * p.ratio)
}

/// How wide the columns of a group are that has this width.
pub fn columns(g: &Group, width: f64) -> Vec<f64> {
    let whole = (width - g.gap * (g.columns.len().max(1) - 1) as f64).max(1.0);
    let fixed = g.columns.iter().map(|share| match share {
        Share::Fixed(length) => length.of(whole),
        Share::Rest(_) => 0.0,
    });
    let fixed: Vec<f64> = fixed.collect();
    let used: f64 = fixed.iter().sum();
    let parts = g.columns.iter().map(|share| match share {
        Share::Fixed(_) => 0.0,
        Share::Rest(part) => *part,
    });
    let parts: f64 = parts.sum();
    // Nobody disappears because the others want everything.
    let least = if parts > 0.0 { whole * 0.1 } else { 0.0 };
    let scale = match (parts > 0.0, used > whole - least) {
        (_, true) => (whole - least) / used,
        (false, false) if g.joined && used > 0.0 => whole / used,
        _ => 1.0,
    };
    let rest = whole - used * scale;
    let all = g.columns.iter().zip(fixed);
    let all = all.map(|(share, fixed)| match share {
        Share::Fixed(_) => fixed * scale,
        Share::Rest(part) => rest * part / parts,
    });
    all.collect()
}

/// Where a group stands in this room, and how wide it is.
pub fn place_of(g: &Group, x: f64, room: f64) -> (f64, f64) {
    place_for(g, x, room, 1.0)
}

fn place_for(g: &Group, x: f64, room: f64, scale: f64) -> (f64, f64) {
    let (x, room) = (x + g.margin.left, room - g.margin.left - g.margin.right);
    let room = room.max(1.0);
    let width = match g.width {
        Some(width) => width.of(room).clamp(1.0, room),
        None if g.shrinks => wanted(g, scale).min(room),
        None => room,
    };
    (x + beside(g.align, room - width), width)
}

fn beside(align: Align, left: f64) -> f64 {
    match align {
        Align::Left | Align::Both => 0.0,
        Align::Centre => left / 2.0,
        Align::Right => left,
    }
}

fn margins(block: &Block) -> (f64, f64) {
    let margin = match block {
        Block::Text(b) => &b.margin,
        Block::Picture(b) => &b.margin,
        Block::Rule(b) => &b.margin,
        Block::Group(b) => &b.margin,
        Block::Side(..) => return (0.0, 0.0),
    };
    (margin.top, margin.bottom)
}

impl<'d> Flow<'d> {
    fn endless(room_for: RoomFor) -> Self {
        Self {
            room_for,
            sheets: vec![Vec::new()],
            at: 0,
            y: 0.0,
            top: 0.0,
            bottom: f64::INFINITY,
            beside: Vec::new(),
            open: Vec::new(),
            link: None,
            free: false,
        }
    }

    fn push(&mut self, place: Place, what: What<'d>) {
        let free = self.free;
        self.sheets[self.at].push(Item { place, what, free });
    }

    /// Goes on on the next page, also with every frame that is open.
    fn turn(&mut self) {
        self.at += 1;
        if self.sheets.len() <= self.at {
            self.sheets.push(Vec::new());
        }
        self.y = self.top;
        self.beside.clear();
        let mut open = std::mem::take(&mut self.open);
        for frame in &mut open {
            self.part(frame);
        }
        self.open = open;
    }

    fn part(&mut self, open: &mut Open<'d>) {
        // What stands beside it was longer, and began this page.
        if open.parts.iter().any(|(at, ..)| *at == self.at) {
            return;
        }
        let (x, y, width) = (open.x, self.y, open.width);
        open.parts.push((self.at, self.sheets[self.at].len(), y));
        let place = Place {
            x,
            y,
            width,
            height: 0.0,
        };
        let (frame, joined, link) = (open.frame, open.joined, open.link);
        self.push(
            place,
            What::Shape {
                frame,
                joined,
                link,
            },
        );
    }

    /// Goes on on the next page when there is not so much room any more.
    fn need(&mut self, height: f64) -> bool {
        let full = self.y + height > self.bottom + 0.01 && self.y > self.top + 0.01;
        if full {
            self.turn();
        }
        full
    }

    fn is_paged(&self) -> bool {
        self.bottom.is_finite()
    }

    /// Below everything that stands at a side.
    fn clear(&mut self) {
        let until = self.beside.iter().map(|b| b.until).fold(self.y, f64::max);
        self.y = until;
        self.beside.clear();
    }

    /// The room for text at this height.
    fn room(&mut self, x: f64, width: f64) -> (f64, f64) {
        let y = self.y;
        self.beside.retain(|b| b.until > y + 0.01);
        let (mut left, mut right) = (x, x + width);
        for b in &self.beside {
            if b.is_left {
                left = left.max(b.edge);
            } else {
                right = right.min(b.edge);
            }
        }
        if right - left < 30.0 && !self.beside.is_empty() {
            self.clear();
            return (x, width);
        }
        (left, right - left)
    }

    fn blocks(&mut self, blocks: &'d [Block], x: f64, width: f64) {
        let around = std::mem::take(&mut self.beside);
        let mut gap = 0.0;
        for block in blocks {
            if let Block::Side(inner, is_left) = block {
                self.y += gap;
                gap = 0.0;
                self.side(inner, *is_left, x, width);
                continue;
            }
            let (above, below) = margins(block);
            self.y += above.max(gap);
            gap = below;
            match block {
                Block::Text(text) => self.text(text, x, width),
                Block::Picture(picture) => self.picture(picture, x, width),
                Block::Rule(rule) => self.rule(rule, x, width),
                Block::Group(group) => self.group(group, x, width),
                Block::Side(..) => {}
            }
        }
        self.y += gap;
        self.clear();
        self.beside = around;
    }

    fn side(&mut self, block: &'d Block, is_left: bool, x: f64, width: f64) {
        let own = widest(block, self.room_for.words).min(width);
        let mut alone = Self::endless(self.room_for);
        // Something with its own place, although it goes down with the text.
        (alone.link, alone.free) = (self.link, true);
        alone.blocks(std::slice::from_ref(block), 0.0, own);
        if alone.y > self.bottom - self.top {
            // It is longer than a page, so nothing stands beside it.
            self.clear();
            self.blocks(std::slice::from_ref(block), x, width);
            return;
        }
        self.need(alone.y);
        // Below another one at the same side.
        let others = self.beside.iter().filter(|b| b.is_left == is_left);
        let from = others.map(|b| b.until).fold(self.y, f64::max);
        let place = if is_left { x } else { x + width - own };
        for mut item in alone.sheets.remove(0) {
            item.shift(place, from);
            self.sheets[self.at].push(item);
        }
        self.beside.push(Beside {
            is_left,
            edge: if is_left { place + own } else { place },
            until: from + alone.y,
        });
    }

    fn picture(&mut self, p: &'d Picture, x: f64, width: f64) {
        self.clear();
        let (x, room) = (x + p.margin.left, width - p.margin.left - p.margin.right);
        let (width, height) = size_of(p, room.max(1.0));
        self.need(height);
        let place = Place {
            x: x + beside(p.align, room - width),
            y: self.y,
            width,
            height,
        };
        self.push(place, What::Picture(p));
        self.y += height;
    }

    fn rule(&mut self, r: &'d Rule, x: f64, width: f64) {
        self.clear();
        let (x, room) = (x + r.margin.left, width - r.margin.left - r.margin.right);
        let width = r.width.map_or(room, |width| width.of(room).min(room));
        self.need(r.edge.width);
        let place = Place {
            x: x + beside(r.align, room - width),
            y: self.y,
            width,
            height: r.edge.width,
        };
        self.push(place, What::Rule(r.edge));
        self.y += r.edge.width;
    }

    // ---- text ----

    fn text(&mut self, text: &'d Text, x: f64, width: f64) {
        let (x, width) = (
            x + text.margin.left,
            (width - text.margin.left - text.margin.right).max(1.0),
        );
        let (up, down) = heights(&text.look, text.line.max(self.room_for.line));
        if text.keeps && self.is_paged() {
            let mut alone = Self::endless(self.room_for);
            alone.lines(text, x, width, (up, down));
            // Two lines of what follows.
            self.need(alone.y + 2.0 * (up + down));
        }
        self.lines(text, x, width, (up, down));
    }

    fn lines(&mut self, text: &'d Text, x: f64, width: f64, usual: (f64, f64)) {
        let mut all = VecDeque::from(words(text));
        for word in &mut all {
            word.width *= self.room_for.words;
        }
        let mut now = Lines {
            text,
            list: Vec::new(),
            begins: true,
            room: self.room(x, width),
            link: self.link,
        };
        let (mut left, mut room) = now.room;
        let mut line: Vec<Word<'d>> = Vec::new();
        let mut used = 0.0;
        while let Some(first) = all.pop_front() {
            let kind = first.kind;
            // Words without a blank between them stay together.
            let mut group = VecDeque::from([first]);
            while kind == Kind::Letters
                && all.front().is_some_and(|next| next.kind == kind)
                && !group.back().is_some_and(|last| last.text.ends_with('-'))
            {
                group.extend(all.pop_front());
            }
            let wide: f64 = group.iter().map(|word| word.width).sum();
            let fits = used + wide <= room + 0.01;
            let starts = kind == Kind::End || kind == Kind::Letters && !fits && !line.is_empty();
            if starts {
                let words = std::mem::take(&mut line);
                let ends = kind == Kind::End;
                (left, room) = self.line(&mut now, words, (left, room), (x, width), usual, ends);
                used = 0.0;
            }
            if kind == Kind::End {
                continue;
            }
            if kind == Kind::Blank || used + wide <= room + 0.01 {
                used += wide;
                line.extend(group);
                continue;
            }
            // It is too long for any line.
            while let Some(word) = group.pop_front() {
                if used + word.width <= room + 0.01 {
                    used += word.width;
                    line.push(word);
                    continue;
                }
                let scale = self.room_for.words;
                let (part, more) = word.split(room - used, line.is_empty(), scale);
                line.extend(part);
                if let Some(more) = more {
                    group.push_front(more);
                }
                let words = std::mem::take(&mut line);
                (left, room) = self.line(&mut now, words, (left, room), (x, width), usual, false);
                used = 0.0;
            }
        }
        if !line.is_empty() {
            self.line(&mut now, line, (left, room), (x, width), usual, true);
        }
        self.done(now);
    }

    /// Puts the lines of a paragraph on the page.
    fn done(&mut self, lines: Lines<'d>) {
        let (Some(first), Some(last)) = (lines.list.first(), lines.list.last()) else {
            return;
        };
        let place = Place {
            x: lines.room.0,
            y: first.top,
            width: lines.room.1,
            height: last.top + last.height - first.top,
        };
        self.push(place, What::Text(lines));
    }

    /// Ends a line. Returns the room for the next one.
    fn line(
        &mut self,
        now: &mut Lines<'d>,
        words: Vec<Word<'d>>,
        (left, room): (f64, f64),
        (x, width): (f64, f64),
        usual: (f64, f64),
        ends: bool,
    ) -> (f64, f64) {
        let text = now.text;
        let (mut up, mut down) = usual;
        for word in &words {
            let (u, d) = heights(word.look, text.line.max(self.room_for.line));
            (up, down) = (up.max(u), down.max(d));
        }
        let height = up + down;
        let (mut left, mut room) = (left, room);
        let sheet = self.at;
        if self.y + height > self.bottom + 0.01 && self.y > self.top + 0.01 {
            let next = Lines {
                text,
                list: Vec::new(),
                begins: now.begins && now.list.is_empty(),
                room: now.room,
                link: now.link,
            };
            let old = std::mem::replace(now, next);
            self.done(old);
            self.turn();
        }
        if self.at != sheet {
            (left, room) = self.room(x, width);
        }
        let last = words.iter().rposition(|word| word.kind != Kind::Blank);
        let shown = &words[..last.map_or(0, |at| at + 1)];
        let long: f64 = shown.iter().map(|word| word.width).sum();
        let blanks = shown.iter().filter(|word| word.kind == Kind::Blank).count();
        let (mut at, mut more) = (left + beside(text.align, room - long), 0.0);
        if text.align == Align::Both && !ends && blanks > 0 {
            more = ((room - long) / blanks as f64).max(0.0);
        }
        if text.align == Align::Both {
            at = left;
        }
        let mut pieces: Vec<Piece<'d>> = Vec::new();
        for (n, word) in words.into_iter().enumerate() {
            let is_blank = word.kind == Kind::Blank;
            let wide = word.width + if is_blank { more } else { 0.0 };
            // Blanks at the end of a line are there, but nobody sees them.
            let wide = if last.is_none_or(|last| n > last) {
                0.0
            } else {
                wide
            };
            match pieces.last_mut() {
                Some(piece) if piece.look == word.look && more == 0.0 => {
                    piece.text.push_str(&word.text);
                    piece.width += wide;
                }
                _ => pieces.push(Piece {
                    x: at,
                    width: wide,
                    text: word.text,
                    look: word.look,
                }),
            }
            at += wide;
        }
        // Lines beside something else are a text of their own.
        let is_same = now.list.is_empty() || now.room == (left, room);
        if !is_same {
            let next = Lines {
                text,
                list: Vec::new(),
                begins: false,
                link: now.link,
                room: (left, room),
            };
            let old = std::mem::replace(now, next);
            self.done(old);
        }
        now.room = (left, room);
        now.list.push(Line {
            base: self.y + up,
            top: self.y,
            height,
            pieces,
            ends,
        });
        self.y += height;
        self.room(x, width)
    }

    // ---- boxes and tables ----

    fn height(&self, lay: impl FnOnce(&mut Self)) -> f64 {
        let mut alone = Self::endless(self.room_for);
        lay(&mut alone);
        alone.y
    }

    fn group(&mut self, g: &'d Group, x: f64, width: f64) {
        self.clear();
        let (x, width) = place_for(g, x, width, self.room_for.words);
        let columns = columns(g, width);
        let whole = self.bottom - self.top;
        for row in 0..g.rows.len() {
            if self.is_paged() {
                let height = self.height(|flow| flow.row(g, row, x, &columns));
                if height <= whole {
                    self.need(height);
                }
            }
            self.row(g, row, x, &columns);
        }
    }

    fn row(&mut self, g: &'d Group, number: usize, x: f64, columns: &[f64]) {
        let row = &g.rows[number];
        let start = (self.at, self.y);
        let mut end = (self.at, self.y + row.height);
        let before = self.link;
        if let Some(link) = &g.link {
            self.link = Some(link);
        }
        // Each cell with where its things are, and where it ends itself.
        let mut cells = Vec::new();
        let (mut left, mut at) = (x, 0);
        for cell in &row.cells {
            let to = (at + cell.span).min(columns.len());
            let own = &columns[at.min(to)..to];
            let width = own.iter().sum::<f64>() + g.gap * (own.len().max(1) - 1) as f64;
            at = to;
            (self.at, self.y) = start;
            let mut open = Open {
                frame: &cell.frame,
                joined: g.joined,
                link: g.link.as_deref(),
                x: left,
                width,
                parts: Vec::new(),
            };
            self.part(&mut open);
            let from = self.sheets[self.at].len();
            self.open.push(open);
            let [top, right, bottom, edge] = if g.joined {
                [0.0; 4]
            } else {
                cell.frame.edges.map(|edge| edge.width)
            };
            self.y += top + cell.padding.top;
            let inside = width - edge - right - cell.padding.left - cell.padding.right;
            let begins = left + edge + cell.padding.left;
            self.blocks(&cell.blocks, begins, inside.max(1.0));
            self.y += cell.padding.bottom + bottom;
            let to = self.sheets[start.0].len();
            if let Some(open) = self.open.pop() {
                cells.push((open, cell.upright, from..to, (self.at, self.y)));
            }
            if (self.at, self.y) > end {
                end = (self.at, self.y);
            }
            left += width + g.gap;
        }
        for (mut open, upright, things, own_end) in cells {
            // It goes on as far as the longest one.
            while open.parts.last().is_some_and(|(at, ..)| *at < end.0) {
                let at = open.parts.last().map_or(0, |(at, ..)| at + 1);
                (self.at, self.y) = (at, self.top);
                self.part(&mut open);
            }
            for (at, number, top) in &open.parts {
                let bottom = if *at == end.0 { end.1 } else { self.bottom };
                self.sheets[*at][*number].place.height = bottom - top;
            }
            if start.0 == end.0 {
                let left = end.1 - own_end.1;
                let down = match upright {
                    Upright::Top => 0.0,
                    Upright::Middle => left / 2.0,
                    Upright::Bottom => left,
                };
                if down > 0.0 {
                    for item in &mut self.sheets[start.0][things] {
                        item.shift(0.0, down);
                    }
                }
            }
        }
        (self.at, self.y) = end;
        self.link = before;
    }
}

impl Item<'_> {
    fn shift(&mut self, right: f64, down: f64) {
        self.place.x += right;
        self.place.y += down;
        if let What::Text(lines) = &mut self.what {
            lines.room.0 += right;
            for line in &mut lines.list {
                line.top += down;
                line.base += down;
                for piece in &mut line.pieces {
                    piece.x += right;
                }
            }
        }
    }
}

/// The pages of a design. `endless`: each of its pages stays one, however long it is.
pub fn lay<'d>(pages: &'d [Page], paper: &Paper, endless: bool) -> Vec<Sheet<'d>> {
    let one = |page| lay_page(page, paper, endless, RoomFor::LETTERS);
    pages.iter().flat_map(one).collect()
}

pub fn lay_page<'d>(
    page: &'d Page,
    paper: &Paper,
    endless: bool,
    room_for: RoomFor,
) -> Vec<Sheet<'d>> {
    let (width, height) = size(paper);
    let edge = margin(paper);
    let mut flow = Flow {
        y: edge,
        top: edge,
        bottom: if endless {
            f64::INFINITY
        } else {
            height - edge
        },
        ..Flow::endless(room_for)
    };
    flow.blocks(&page.blocks, edge, width - 2.0 * edge);
    let long = if endless {
        height.max(flow.y + edge)
    } else {
        height
    };
    (flow.bottom, flow.free, flow.top) = (f64::INFINITY, true, 0.0);
    for free in &page.free {
        let (x, y) = (free.x.of(width), free.y.of(height));
        (flow.at, flow.y) = (0, y.min(long));
        let room = (width - x).max(1.0);
        flow.blocks(std::slice::from_ref(&free.block), x, room);
    }
    let sheets = flow.sheets.into_iter().map(|items| Sheet {
        items,
        height: long,
    });
    sheets.collect()
}

/// How high blocks are that have so much room.
pub fn height_of(blocks: &[Block], width: f64) -> f64 {
    let mut flow = Flow::endless(RoomFor::LETTERS);
    flow.blocks(blocks, 0.0, width);
    flow.y
}

/// The width of a block where there is so much room.
pub fn width_in(block: &Block, room: f64) -> f64 {
    match block {
        Block::Group(g) => place_of(g, 0.0, room).1,
        Block::Picture(p) => size_of(p, room).0,
        block => widest(block, 1.0).min(room),
    }
}
