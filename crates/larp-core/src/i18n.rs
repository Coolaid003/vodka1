//! The texts of the key-mapping page (`larp_hle::keymapscreen`) in the
//! title's languages, from the Native K&M fork's `locales/*.json`: only the
//! part of that fork's display-language module the page reads
//! ([`language`], [`lookup_for`]). The layer's own language is
//! `LARP_LANGUAGE`, else the first of the system's UI languages bundled
//! here, else English.

use std::sync::OnceLock;

pub const LANGUAGE: &str = "LARP_LANGUAGE";

struct Catalog {
    tag: &'static str,
    aliases: &'static [&'static str],
    messages: &'static [(&'static str, &'static str)],
}

impl Catalog {
    fn message(&self, key: &str) -> Option<&'static str> {
        let index = self.messages.binary_search_by_key(&key, |&(key, _)| key).ok()?;
        Some(self.messages[index].1)
    }
}

include!("i18n_keymap.rs");

fn find_index(tag: &str) -> Option<usize> {
    let tag = tag.trim().split(['.', '@']).next().unwrap_or_default().replace('_', "-");
    let mut candidate = tag.as_str();
    loop {
        if let Some(index) = CATALOGS.iter().position(|locale| {
            locale.tag.eq_ignore_ascii_case(candidate)
                || locale.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(candidate))
        }) {
            return Some(index);
        }
        (candidate, _) = candidate.rsplit_once('-')?;
    }
}

fn selected() -> usize {
    static SELECTED: OnceLock<usize> = OnceLock::new();
    *SELECTED.get_or_init(|| {
        let explicit = std::env::var(LANGUAGE).ok();
        match explicit.as_deref().map(str::trim).filter(|tag| !tag.is_empty()) {
            Some(tag) if !tag.eq_ignore_ascii_case("auto") && !tag.eq_ignore_ascii_case("system") => find_index(tag),
            _ => system_languages().iter().find_map(|tag| find_index(tag)),
        }
        .unwrap_or(ENGLISH)
    })
}

/// The layer's language: a bundled tag (`en`, `pt-BR`...).
pub fn language() -> &'static str {
    CATALOGS[selected()].tag
}

/// The message `key` in the layer's language (English where it lacks it).
pub fn lookup(key: &str) -> Option<&'static str> {
    lookup_for(language(), key)
}

/// The message `key` in the language `tag` (English where that language
/// lacks it or is not bundled), whatever language is selected: for texts
/// that follow another language than the layer's (the title's own).
pub fn lookup_for(tag: &str, key: &str) -> Option<&'static str> {
    let catalog = &CATALOGS[find_index(tag).unwrap_or(ENGLISH)];
    catalog.message(key).or_else(|| CATALOGS[ENGLISH].message(key))
}

#[cfg(windows)]
fn system_languages() -> Vec<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserPreferredUILanguages(flags: u32, count: *mut u32, names: *mut u16, size: *mut u32) -> i32;
    }
    const MUI_LANGUAGE_NAME: u32 = 8;
    let mut count = 0u32;
    let mut size = 0u32;
    // SAFETY: a size query (null buffer, size 0).
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, std::ptr::null_mut(), &mut size) } == 0 {
        return Vec::new();
    }
    let mut names = vec![0u16; size as usize];
    // SAFETY: `names` holds exactly `size` UTF-16 units.
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, names.as_mut_ptr(), &mut size) } == 0 {
        return Vec::new();
    }
    names
        .split(|&unit| unit == 0)
        .take_while(|tag| !tag.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

#[cfg(not(windows))]
fn system_languages() -> Vec<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|key| std::env::var(key).ok().filter(|tag| !tag.is_empty()))
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogs_are_sorted_and_fall_back_to_english() {
        for catalog in CATALOGS {
            assert!(catalog.messages.windows(2).all(|w| w[0].0 < w[1].0), "{}", catalog.tag);
        }
        assert_eq!(CATALOGS[ENGLISH].tag, "en");
        assert_eq!(find_index("pt"), find_index("pt-BR"));
        assert_eq!(lookup_for("xx", "keymap_page.already_used_by"), Some("is already used by"));
    }
}
