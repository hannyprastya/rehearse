//! What each of one's own recordings was made for. A step's words may change once its recording is
//! made: that is told when the video is drawn, so that who watches it isn't the first to notice.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

/// The file it is kept in, beside the voice's lines.
const BOOK: &str = "recorded.json";

/// A recording, played in a guide.
#[derive(Debug, Clone, PartialEq)]
pub struct Played {
    /// As the YAML names it, and where that is.
    pub name: String,
    pub file: PathBuf,
    /// What it says, and whether the YAML says so; else it is what the guide shows.
    pub says: String,
    pub told: bool,
}

/// What a recording was when it was first played with its words.
#[derive(Debug, Clone, PartialEq)]
struct Made {
    sound: String,
    told: bool,
    says: BTreeSet<String>,
}

impl Made {
    fn read(v: &Value) -> Option<Made> {
        let says = v["says"].as_array()?.iter().filter_map(Value::as_str).map(String::from).collect();
        Some(Made { sound: v["sound"].as_str()?.into(), told: v["told"].as_bool()?, says })
    }

    fn value(&self) -> Value {
        json!({ "sound": self.sound, "told": self.told, "says": self.says })
    }
}

/// The recordings of one guide (`guide` names it, the same each time) whose words are not what they
/// were when the recording was made, each told in a line. The others are kept in `folder`, to be
/// looked at the next time. Another recording under the same name is a new one, and so is one whose
/// words the YAML now gives.
pub fn outdated(folder: &Path, guide: &str, played: &[Played]) -> Result<Vec<String>, String> {
    let at = folder.join(BOOK);
    let said = |e: &dyn std::fmt::Display| format!("{}: {e}", at.display());
    let was: Map<String, Value> = match std::fs::read(&at) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| said(&e))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Map::new(),
        Err(e) => return Err(said(&e)),
    };
    // One recording may be played at several steps, with other words at each.
    let mut now: BTreeMap<&str, Made> = BTreeMap::new();
    for p in played {
        let sound = std::fs::read(&p.file).map_err(|e| format!("{}: {e}", p.file.display()))?;
        let sound = rehearse_voice::name_of(&sound);
        let made = now.entry(&p.name).or_insert(Made { sound, told: p.told, says: BTreeSet::new() });
        made.says.insert(p.says.clone());
    }
    let mut book = was.clone();
    let mut changed = Vec::new();
    for (name, made) in now {
        let before = was.get(guide).and_then(|g| Made::read(g.get(name)?));
        match before.filter(|b| b.sound == made.sound && b.told == made.told) {
            Some(before) => {
                let known: BTreeSet<String> = before.says.iter().map(|w| heard(w)).collect();
                let Some(new) = made.says.iter().find(|w| !known.contains(&heard(w))) else { continue };
                let then = before.says.iter().map(|w| format!("“{w}”")).collect::<Vec<_>>().join(", ");
                let right = match made.told {
                    true => format!("take it out of {}", at.display()),
                    false => "write what it says beside it: speak: { file: …, words: … }".into(),
                };
                changed.push(format!(
                    "{name} was recorded for {then}, and its step now says “{new}”: record it again. If it is right as \
                     it is, {right}"
                ));
            }
            None => {
                let ours = book.entry(guide).or_insert_with(|| json!({}));
                ours[name] = made.value();
            }
        }
    }
    if book != was {
        std::fs::create_dir_all(folder).map_err(|e| said(&e))?;
        let json = serde_json::to_vec_pretty(&book).map_err(|e| said(&e))?;
        std::fs::write(&at, json).map_err(|e| said(&e))?;
    }
    Ok(changed)
}

/// Words as one hears them: a comma or a capital more is the same recording.
fn heard(words: &str) -> String {
    let letters = words.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect::<String>();
    letters.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn words_that_changed_since_a_recording_was_made_are_told_until_it_is_put_right() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pay.wav");
        std::fs::write(&file, "one").unwrap();
        let folder = dir.path().join("guides/.voice");
        let played = |says: &str, told: bool| Played {
            name: "audio/pay.wav".into(),
            file: file.clone(),
            says: says.into(),
            told,
        };
        let of = |guide: &str, all: &[Played]| outdated(&folder, guide, all).unwrap();
        let one = |says: &str, told: bool| of("flows/pay.yaml, en", &[played(says, told)]);
        assert!(one("Tap Pay.", false).is_empty(), "what it is first played with is what it was made for");
        assert!(one("Tap pay", false).is_empty(), "it sounds the same");
        for _ in 0..2 {
            let t = one("Tap Pay now.", false);
            assert!(t[0].starts_with(
                "audio/pay.wav was recorded for “Tap Pay.”, and its step now says “Tap Pay now.”: record it again."
            ));
            assert!(t[0].ends_with("beside it: speak: { file: …, words: … }"), "{t:?}");
        }
        assert!(of("flows/other.yaml, en", &[played("Then pay.", false)]).is_empty(), "each guide has its own");
        // Its words given: right as it is, whatever the guide shows, until they change themselves.
        assert!(one("Then pay.", true).is_empty());
        assert!(one("Then pay.", true).is_empty());
        assert!(one("Then you pay.", true)[0].contains("take it out of "));
        // Recorded again.
        std::fs::write(&file, "two").unwrap();
        assert!(one("Then you pay.", true).is_empty());
        assert_eq!(one("Then pay.", true).len(), 1);
    }

    #[test]
    fn a_recording_played_at_two_steps_was_made_for_the_words_of_both() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("next.wav");
        std::fs::write(&file, "one").unwrap();
        let of = |says: [&str; 2]| {
            let played =
                says.map(|s| Played { name: "next.wav".into(), file: file.clone(), says: s.into(), told: false });
            outdated(dir.path(), "x", &played).unwrap()
        };
        assert!(of(["Tap Next.", "Then Next."]).is_empty());
        assert!(of(["Tap Next.", "Then Next."]).is_empty());
        assert_eq!(of(["Tap Next.", "Tap Done."]).len(), 1);
    }
}
