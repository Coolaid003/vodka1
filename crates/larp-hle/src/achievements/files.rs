//! The achievements' files, beside the title's `settings.ini`: the progress,
//! the names and the shares of players, with VODKA's built-in lists. Only
//! `std`: the launcher's achievements page compiles this file too (`#[path]`),
//! so the game and the launcher read them the same way.

use std::collections::BTreeMap;
use std::path::Path;

/// The progress file's name, beside `settings.ini`.
pub(crate) const FILE: &str = "achievements.txt";
/// The settings' file.
pub(crate) const CONFIG_FILE: &str = "achievements.ini";
/// The user's own names.
pub(crate) const NAMES_FILE: &str = "achievements-names.txt";
/// The share of players who have each achievement (`<id> <share>%`).
pub(crate) const RARITY_FILE: &str = "achievements-rarity.txt";

/// The most achievements kept; a title has tens of them.
pub(crate) const MAX_IDS: usize = 1024;

const HEADER: &str = "# VODKA achievement progress, kept on this PC only: <id>\\t<percent>\\t<unlocked at, Unix seconds>\n";

/// The largest file read; the lists are a few kilobytes.
const MAX_FILE: u64 = 1 << 20;

/// Held by fewer players than this many hundredths of a percent is rare,
/// unless `achievements.ini` says otherwise.
pub(crate) const RARE_SHARE: u16 = 1000;

/// One achievement's progress.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Got {
    /// 0 to 100; 100 is unlocked.
    pub(crate) percent: u8,
    /// When it was unlocked here (Unix seconds); 0 when not unlocked or not
    /// known.
    pub(crate) when: u64,
}

impl Got {
    pub(crate) fn unlocked(self) -> bool {
        self.percent >= 100
    }
}

/// Progress by id.
pub(crate) type Progress = BTreeMap<u32, Got>;

/// A progress file's text and how many lines were not understood: lines of
/// `<id> <percent> [<unlocked at>]` (any spaces or tabs), `#` comments and
/// blank lines skipped. None when it has lines and none of them is valid,
/// so that such a file is never written over.
pub(crate) fn parse_file(text: &str) -> Option<(Progress, usize)> {
    let mut out = Progress::new();
    let (mut lines, mut skipped) = (0, 0);
    for line in text.trim_start_matches('\u{FEFF}').lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        lines += 1;
        let mut f = line.split_whitespace();
        let (Some(id), Some(percent)) = (
            f.next().and_then(|t| t.parse::<u32>().ok()),
            f.next().and_then(|t| t.parse::<u32>().ok()),
        ) else {
            skipped += 1;
            continue;
        };
        let when = match f.next() {
            None => Some(0),
            Some(t) => t.parse::<u64>().ok(),
        };
        let (Some(when), None) = (when, f.next()) else {
            skipped += 1;
            continue;
        };
        if out.len() >= MAX_IDS && !out.contains_key(&id) {
            continue;
        }
        let percent = percent.min(100) as u8;
        let at = out.entry(id).or_default();
        if percent >= at.percent {
            *at = Got {
                percent,
                when: if percent >= 100 { when } else { 0 },
            };
        }
    }
    (lines == 0 || !out.is_empty()).then_some((out, skipped))
}

/// The file's text for `progress`.
pub(crate) fn format_file(progress: &Progress) -> String {
    let mut out = String::from(HEADER);
    for (id, got) in progress {
        out.push_str(&format!("{id}\t{}\t{}\n", got.percent, got.when));
    }
    out
}

/// A text file's text: UTF-16 by its byte order mark, else UTF-8 (a byte
/// order mark dropped, anything not UTF-8 replaced).
pub(crate) fn decode(bytes: &[u8]) -> String {
    let utf16 = |bytes: &[u8], le: bool| {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|p| {
                if le {
                    u16::from_le_bytes([p[0], p[1]])
                } else {
                    u16::from_be_bytes([p[0], p[1]])
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, false),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// A small text file's text. An error for one past [`MAX_FILE`].
pub(crate) fn read_text(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_FILE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the file is too large",
        ));
    }
    Ok(decode(&bytes))
}

/// Reads a progress file, and how many of its lines were not understood:
/// missing is empty. An error for a file that cannot be read or has no valid
/// line.
pub(crate) fn read_progress(path: &Path) -> std::io::Result<(Progress, usize)> {
    match read_text(path) {
        Ok(text) => parse_file(&text)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "no valid line")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lang {
    En,
    Pl,
}

/// The language for a locale name ("pl-PL").
pub(crate) fn lang_of(locale: &str) -> Lang {
    if locale.to_ascii_lowercase().starts_with("pl") {
        Lang::Pl
    } else {
        Lang::En
    }
}

/// An achievement's grade, as a console's trophies have them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Grade {
    #[default]
    Bronze,
    Silver,
    Gold,
    Platinum,
}

/// One achievement as the user named it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) name: String,
    pub(crate) detail: String,
    pub(crate) points: Option<u32>,
    /// Folded among the hidden achievements until it unlocks.
    pub(crate) secret: bool,
    /// How many it takes, to show its progress as a count.
    pub(crate) goal: Option<u32>,
    /// Its grade, when the list gives one.
    pub(crate) grade: Option<Grade>,
    /// How many players have it, in hundredths of a percent (4300: 43 %),
    /// when known (`~43%` in the list or `achievements-rarity.txt`).
    pub(crate) rarity: Option<u16>,
    /// Marked rare by hand (`rare`), whatever its share.
    pub(crate) rare: bool,
    /// It can be missed for good (`missable`).
    pub(crate) missable: bool,
}

impl Entry {
    /// Whether it is rare: marked so, or held by fewer players than
    /// `threshold` hundredths of a percent.
    pub(crate) fn is_rare(&self, threshold: u16) -> bool {
        self.rare || self.rarity.is_some_and(|r| r < threshold)
    }
}

/// A share of players, `~43%`, `43%`, `0.25%` or `<1%`, in hundredths
/// of a percent.
pub(crate) fn rarity_of(field: &str) -> Option<u16> {
    let t = field.trim().trim_start_matches('~');
    let (under, t) = match t.strip_prefix('<') {
        Some(rest) => (true, rest.trim()),
        None => (false, t),
    };
    let pct: f32 = t.strip_suffix('%')?.trim().replace(',', ".").parse().ok()?;
    if !(0.0..=100.0).contains(&pct) {
        return None;
    }
    let hundredths = (pct * 100.0).round() as u16;
    Some(if under {
        hundredths.saturating_sub(1).max(1)
    } else {
        hundredths
    })
}

/// The user's names: `<id>=<name> | <description> | <points> | secret`
/// lines (`#` and `;` comments); any one field is enough. Further fields,
/// in any order: `/<goal>`, a grade (`bronze`, `silver`, `gold`,
/// `platinum`), a share of players (`~43%`), `rare` and `missable`.
pub(crate) fn parse_names(text: &str) -> BTreeMap<u32, Entry> {
    text.trim_start_matches('\u{FEFF}')
        .lines()
        .filter_map(|line| {
            let t = line.trim();
            if t.starts_with(['#', ';']) {
                return None;
            }
            let (id, rest) = t.split_once('=')?;
            let id = id.trim().parse().ok()?;
            let mut fields = rest.split('|').map(str::trim);
            let mut e = Entry {
                name: fields.next().unwrap_or("").to_owned(),
                detail: fields.next().unwrap_or("").to_owned(),
                ..Entry::default()
            };
            for f in fields {
                if let Some(goal) = f.strip_prefix('/').and_then(|g| g.trim().parse().ok()) {
                    e.goal = Some(goal).filter(|&g| g > 0);
                } else if let Ok(points) = f.parse() {
                    e.points = Some(points);
                } else if let Some(r) = rarity_of(f) {
                    e.rarity = Some(r);
                } else {
                    match f.to_lowercase().as_str() {
                        "secret" | "hidden" | "ukryte" | "ukryty" | "tajne" => e.secret = true,
                        "bronze" | "brąz" => e.grade = Some(Grade::Bronze),
                        "silver" | "srebro" => e.grade = Some(Grade::Silver),
                        "gold" | "złoto" => e.grade = Some(Grade::Gold),
                        "platinum" | "platyna" => e.grade = Some(Grade::Platinum),
                        "rare" | "rzadkie" => e.rare = true,
                        "missable" | "do przegapienia" => e.missable = true,
                        _ => {}
                    }
                }
            }
            (e != Entry::default()).then_some((id, e))
        })
        .collect()
}

/// The names' file for a language: `achievements-names-en.txt`.
pub(crate) fn names_file_for(lang: Lang) -> String {
    let code = match lang {
        Lang::En => "en",
        Lang::Pl => "pl",
    };
    NAMES_FILE.replace(".txt", &format!("-{code}.txt"))
}

/// VODKA's own figures for some titles' achievements (points, goals and
/// grades; no names, descriptions or pictures), by title id.
const BUILT_IN: &[(u32, &str)] = &[(0x7952_987A, include_str!("titles/7952987A.txt"))];

/// The built-in list of `title`'s achievements, if VODKA has one.
pub(crate) fn built_in_list(title: u32) -> Option<&'static str> {
    BUILT_IN
        .iter()
        .find(|(id, _)| *id == title)
        .map(|(_, list)| *list)
}

/// `title`'s names: the user's, from the language's own file in `dir` (else
/// `achievements-names.txt`), over the built-in figures if there are any (a
/// field the user left out keeps its built-in value); and the shares of
/// players.
pub(crate) fn read_names(dir: Option<&Path>, title: u32, lang: Lang) -> BTreeMap<u32, Entry> {
    let own = |name: &str| dir.and_then(|d| read_text(&d.join(name)).ok());
    let mut names = built_in_list(title).map(parse_names).unwrap_or_default();
    if let Some(text) = own(&names_file_for(lang)).or_else(|| own(NAMES_FILE)) {
        for (id, own) in parse_names(&text) {
            let e = names.entry(id).or_default();
            *e = Entry {
                points: own.points.or(e.points),
                goal: own.goal.or(e.goal),
                grade: own.grade.or(e.grade),
                secret: own.secret || e.secret,
                rare: own.rare || e.rare,
                missable: own.missable || e.missable,
                ..own
            };
        }
    }
    // The built-in shares, where the lists gave none; then the user's own.
    if let Some(list) = built_in_rarity(title) {
        for (id, r) in parse_rarity(list) {
            let e = names.entry(id).or_default();
            e.rarity = e.rarity.or(Some(r));
        }
    }
    if let Some(text) = own(RARITY_FILE) {
        for (id, r) in parse_rarity(&text) {
            names.entry(id).or_default().rarity = Some(r);
        }
    }
    names
}

/// VODKA's own shares of players for some titles' achievements (public
/// figures, the sources in each file's head), by title id.
const BUILT_IN_RARITY: &[(u32, &str)] =
    &[(0x7952_987A, include_str!("titles/7952987A-rarity.txt"))];

pub(crate) fn built_in_rarity(title: u32) -> Option<&'static str> {
    BUILT_IN_RARITY
        .iter()
        .find(|(id, _)| *id == title)
        .map(|(_, list)| *list)
}

/// `achievements-rarity.txt`: `<id> <share>` lines (`12 3.5%`, `#`
/// comments), the share of players who have each, for the rarity shown.
pub(crate) fn parse_rarity(text: &str) -> BTreeMap<u32, u16> {
    text.trim_start_matches('\u{FEFF}')
        .lines()
        .filter_map(|line| {
            let t = line.trim();
            if t.starts_with(['#', ';']) {
                return None;
            }
            let mut parts = t.split(|c: char| c.is_whitespace() || c == '=' || c == '\t');
            let id = parts.next()?.trim().parse().ok()?;
            let share = parts.find(|p| !p.is_empty())?;
            let share = if share.ends_with('%') {
                share.to_owned()
            } else {
                format!("{share}%")
            };
            Some((id, rarity_of(&share)?))
        })
        .collect()
}
