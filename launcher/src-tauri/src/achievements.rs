//! The achievements page: the progress the game keeps in
//! `<data>/<TITLE ID>/achievements.txt`, with the names and shares the game's
//! own page shows. Read only: the game writes the progress.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use tauri::async_runtime;

use crate::{Reply, reply, save_import::TITLE};

// The game's own reading of the files, shared so the two never differ.
#[allow(dead_code)]
#[path = "../../../crates/larp-hle/src/achievements/files.rs"]
mod files;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Achievement {
    id: u32,
    name: String,
    detail: String,
    points: Option<u32>,
    percent: u8,
    /// How many it takes, when its progress is a count.
    goal: Option<u32>,
    unlocked: bool,
    /// Unix seconds; `None` when not unlocked or not known.
    unlocked_at: Option<u64>,
    /// Story spoilers: the page masks it until it unlocks.
    secret: bool,
    platinum: bool,
    /// Players who have it, in percent.
    share: Option<f32>,
    rare: bool,
    missable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Achievements {
    /// The game has written its progress file.
    recorded: bool,
    unlocked: usize,
    list: Vec<Achievement>,
}

fn read(data_dir: &Path, language: &str) -> Result<Achievements> {
    ensure!(
        !data_dir.as_os_str().is_empty(),
        "Choose the data directory in Settings → Launcher → Folders first."
    );
    let dir = data_dir.join(TITLE);
    let path = dir.join(files::FILE);
    let (progress, _) =
        files::read_progress(&path).with_context(|| format!("reading {}", path.display()))?;
    let title = u32::from_str_radix(TITLE, 16)?;
    let mut names = files::read_names(Some(&dir), title, files::lang_of(language));
    // One the game reported and no list names is still shown, by its number.
    for id in progress.keys() {
        names.entry(*id).or_default();
    }
    let list: Vec<_> = names
        .into_iter()
        .map(|(id, entry)| {
            let got = progress.get(&id).copied().unwrap_or_default();
            Achievement {
                id,
                points: entry.points,
                percent: got.percent,
                goal: entry.goal,
                unlocked: got.unlocked(),
                unlocked_at: (got.unlocked() && got.when > 0).then_some(got.when),
                secret: entry.secret,
                platinum: entry.grade == Some(files::Grade::Platinum),
                share: entry.rarity.map(|hundredths| f32::from(hundredths) / 100.0),
                rare: entry.is_rare(files::RARE_SHARE),
                missable: entry.missable,
                name: entry.name,
                detail: entry.detail,
            }
        })
        .collect();
    Ok(Achievements {
        recorded: path.is_file(),
        unlocked: list.iter().filter(|a| a.unlocked).count(),
        list,
    })
}

#[tauri::command]
pub(crate) async fn get_achievements(data_dir: PathBuf, language: String) -> Reply<Achievements> {
    async_runtime::spawn_blocking(move || reply(read(&data_dir, &language)))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_shows_the_games_progress_over_the_built_in_list() {
        let data = tempfile::tempdir().unwrap();
        let none = read(data.path(), "en").unwrap();
        assert!(!none.recorded);
        assert_eq!((none.unlocked, none.list.len()), (0, 55));
        assert!(
            !data.path().join(TITLE).exists(),
            "reading makes no folders"
        );

        let dir = data.path().join(TITLE);
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(
            dir.join(files::FILE),
            "# head\n1\t100\t1797595980\n2\t100\t0\n13\t11\t0\n900\t40\t0\n",
        )
        .unwrap();
        let some = read(data.path(), "en").unwrap();
        let of = |id| some.list.iter().find(|a| a.id == id).unwrap();
        assert!(some.recorded);
        assert_eq!((some.unlocked, some.list.len()), (2, 56));
        assert_eq!(
            (of(1).unlocked, of(1).unlocked_at),
            (true, Some(1_797_595_980))
        );
        assert_eq!(
            (of(2).unlocked, of(2).unlocked_at),
            (true, None),
            "unlocked, time not known"
        );
        assert_eq!((of(13).unlocked, of(13).percent), (false, 11));
        assert!(of(900).name.is_empty(), "no list names it");
        assert!(of(1).secret && of(1).share.is_some() && of(1).points.is_some());
        assert!(
            some.list
                .iter()
                .all(|a| a.name.is_empty() && a.detail.is_empty()),
            "no names are built in"
        );
        assert_eq!(some.list.iter().filter(|a| a.platinum).count(), 1);

        std::fs::write(dir.join(files::NAMES_FILE), "2=Mine | My words\n").unwrap();
        let own = read(data.path(), "en").unwrap();
        assert_eq!(own.list[1].name, "Mine");
        assert_eq!(
            (own.list[1].points, own.list[1].secret),
            (some.list[1].points, true),
            "what the user left out stays built in"
        );

        std::fs::write(dir.join(files::FILE), "not a progress file\n").unwrap();
        assert!(read(data.path(), "en").is_err());
        assert!(read(Path::new(""), "en").is_err());
    }
}
