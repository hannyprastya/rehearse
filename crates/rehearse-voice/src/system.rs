//! The voices this machine has: Windows' own, macOS' `say`, and `espeak-ng` on Linux. Nothing that is
//! said leaves the machine.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::Asked;

/// A line takes well under a second; the first may wait for the voice to be loaded.
const LIMIT: Duration = Duration::from_secs(60);
/// Words a minute, as `say` and `espeak-ng` count them, at a speed of 1.
const WORDS: f64 = 175.0;

/// What a line takes to be said here: a program, what it is given, and what it reads.
#[derive(Debug, PartialEq)]
struct Told {
    program: &'static str,
    args: Vec<String>,
    reads: String,
}

/// Has `asked` said into `out`, a WAV.
pub(crate) async fn speak(asked: &Asked, out: &Path) -> Result<(), String> {
    if cfg!(windows) {
        return run(windows(asked, out)).await.map(drop);
    }
    if cfg!(target_os = "macos") {
        let all = run(Told { program: "say", args: vec!["-v".into(), "?".into()], reads: String::new() }).await?;
        let language = asked.language.as_deref().unwrap_or("en");
        // `say` speaks with another voice, and says nothing of it, when it has none of the name it is given.
        let voice = match asked.voice.as_str() {
            "" => mac_voice(&all, language).ok_or_else(|| format!("no voice for {language}")),
            named => mac_named(&all, named, language).ok_or_else(|| format!("no voice named {named}")),
        };
        let voice = voice.map_err(|none| {
            let has = mac_voices(&all).into_iter().filter(|(_, l)| near(l, language)).map(|(name, _)| name);
            let has = has.collect::<Vec<_>>().join(", ");
            let has = if has.is_empty() { String::new() } else { format!(". For {language} it has {has}") };
            format!(
                "the machine's voice: this Mac has {none}{has}; System Settings add more, under Accessibility, Spoken \
                 Content"
            )
        })?;
        return run(mac(asked, &voice, out)).await.map(drop);
    }
    let mut last = String::new();
    for voice in linux_voices(asked) {
        match run(linux(asked, &voice, out)).await {
            Ok(_) => return Ok(()),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Runs it, and gives what it wrote; fails with what it said was wrong.
async fn run(told: Told) -> Result<String, String> {
    let program = told.program;
    let mut child = Command::new(program)
        .args(&told.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| match (e.kind(), program) {
            (std::io::ErrorKind::NotFound, "espeak-ng") => {
                "the machine's voice here is espeak-ng, which is not installed: `sudo apt install espeak-ng`, or as your \
                 system has it"
                    .to_string()
            }
            _ => format!("the machine's voice: {program}: {e}"),
        })?;
    if let Some(mut to) = child.stdin.take() {
        // One that is done with it before its end says why itself.
        let _ = to.write_all(told.reads.as_bytes()).await;
    }
    let done = tokio::time::timeout(LIMIT, child.wait_with_output());
    let done = done.await.map_err(|_| format!("the machine's voice took more than {}s", LIMIT.as_secs()))?;
    let done = done.map_err(|e| format!("the machine's voice: {program}: {e}"))?;
    if done.status.success() {
        return Ok(String::from_utf8_lossy(&done.stdout).into_owned());
    }
    let why = String::from_utf8_lossy(&done.stderr);
    let why = why.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("it gave no reason").to_string();
    Err(format!("the machine's voice: {why}"))
}

/// Windows' speech, by way of the PowerShell every Windows has. What it is to say comes in what it
/// reads, so no word of it is taken for a command.
const WINDOWS: &str = r#"
$ErrorActionPreference = 'Stop'
try {
  $read = New-Object IO.StreamReader([Console]::OpenStandardInput(), [Text.Encoding]::UTF8)
  $asked = $read.ReadToEnd() | ConvertFrom-Json
  Add-Type -AssemblyName System.Runtime.WindowsRuntime
  $kind = [Windows.Media.SpeechSynthesis.SpeechSynthesizer, Windows.Media.SpeechSynthesis, ContentType=WindowsRuntime]
  $all = @($kind::AllVoices)
  $short = ($asked.language -split '-')[0]
  if ($asked.voice) {
    $voice = $all | Where-Object { $_.DisplayName -eq $asked.voice -or $_.DisplayName -eq ('Microsoft ' + $asked.voice) } | Select-Object -First 1
    $none = 'it has no voice named ' + $asked.voice
  } else {
    $voice = @($all | Where-Object { $_.Language -eq $asked.language }) + @($all | Where-Object { ($_.Language -split '-')[0] -eq $short }) | Select-Object -First 1
    $none = 'it has no voice for ' + $asked.language
  }
  if (-not $voice) {
    throw ($none + '. It has ' + (($all | ForEach-Object { $_.DisplayName + ' (' + $_.Language + ')' }) -join ', ') + '; Windows'' settings add more, under Time & language, Speech')
  }
  $speaker = New-Object Windows.Media.SpeechSynthesis.SpeechSynthesizer
  $speaker.Voice = $voice
  $speaker.Options.SpeakingRate = $asked.speed
  $asTask = [WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' } | Select-Object -First 1
  $task = $asTask.MakeGenericMethod([Windows.Media.SpeechSynthesis.SpeechSynthesisStream]).Invoke($null, @($speaker.SynthesizeTextToStreamAsync($asked.text)))
  $sound = [IO.WindowsRuntimeStreamExtensions]::AsStreamForRead($task.GetAwaiter().GetResult())
  $file = [IO.File]::Create($asked.out)
  $sound.CopyTo($file)
  $file.Close()
} catch {
  $said = New-Object IO.StreamWriter([Console]::OpenStandardError(), (New-Object Text.UTF8Encoding($false)))
  $said.WriteLine($_.Exception.Message)
  $said.Flush()
  exit 1
}
"#;

fn windows(asked: &Asked, out: &Path) -> Told {
    let reads = serde_json::json!({
        "text": asked.text,
        "voice": asked.voice,
        "language": asked.language.as_deref().unwrap_or("en").replace('_', "-"),
        "speed": asked.speed(),
        "out": out,
    });
    Told {
        program: "powershell",
        args: ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", WINDOWS].map(String::from).to_vec(),
        reads: reads.to_string(),
    }
}

fn mac(asked: &Asked, voice: &str, out: &Path) -> Told {
    let speed = (WORDS * asked.speed()).round().to_string();
    let out = out.to_string_lossy();
    let args = ["-v", voice, "-r", &speed, "-o", &out, "--file-format=WAVE", "--data-format=LEI16@22050", "-f", "-"];
    Told { program: "say", args: args.map(String::from).to_vec(), reads: asked.text.clone() }
}

/// The voices of macOS that sing, whisper or ring, and those made to sound like a machine: a language's
/// first voice, by the alphabet, is often one of them.
const MAC_ODD: &[&str] = &[
    "Albert",
    "Bad News",
    "Bahh",
    "Bells",
    "Boing",
    "Bubbles",
    "Cellos",
    "Eddy",
    "Flo",
    "Fred",
    "Good News",
    "Grandma",
    "Grandpa",
    "Jester",
    "Junior",
    "Kathy",
    "Organ",
    "Ralph",
    "Reed",
    "Rocko",
    "Sandy",
    "Shelley",
    "Superstar",
    "Trinoids",
    "Whisper",
    "Wobble",
    "Zarvox",
];

/// The voices `say -v ?` lists, each with its language: `Anna    de_DE    # Hallo!`.
fn mac_voices(list: &str) -> Vec<(&str, &str)> {
    let voice = |l: &'_ str| -> Option<(usize, usize)> {
        let told = l.split('#').next()?.trim_end();
        let at = told.rfind(char::is_whitespace)?;
        Some((at, told.len()))
    };
    list.lines().filter_map(|l| voice(l).map(|(at, end)| (l[..at].trim(), l[at..end].trim()))).collect()
}

/// Whether two languages are the same, as `en_GB` and `en-gb` are.
fn same(one: &str, other: &str) -> bool {
    one.replace('-', "_").eq_ignore_ascii_case(&other.replace('-', "_"))
}

/// Whether two languages are the same but for where they are spoken.
fn near(one: &str, other: &str) -> bool {
    let short = |l: &str| l.split(['-', '_']).next().unwrap_or_default().to_lowercase();
    short(one) == short(other)
}

/// Whether `voice` is `name`, or `name` for some language: `Eddy (French (Canada))`.
fn is_named(voice: &str, name: &str) -> bool {
    let (voice, name) = (voice.to_lowercase(), name.trim().to_lowercase());
    voice == name || voice.strip_prefix(&name).is_some_and(|rest| rest.starts_with(" ("))
}

/// A voice for a language, of those a Mac has.
fn mac_voice(list: &str, language: &str) -> Option<String> {
    let all = mac_voices(list);
    let usual = |name: &str| !MAC_ODD.iter().any(|o| is_named(name, o));
    let find = |fits: &dyn Fn(&str, &str) -> bool| {
        all.iter().find(|(name, l)| fits(name, l)).map(|(name, _)| (*name).to_string())
    };
    find(&|name, l| same(l, language) && usual(name))
        .or_else(|| find(&|name, l| near(l, language) && usual(name)))
        .or_else(|| find(&|_, l| near(l, language)))
}

/// The voice of this name a Mac has: where it has one for each of several languages, that language's.
fn mac_named(list: &str, name: &str, language: &str) -> Option<String> {
    let mut all = mac_voices(list);
    all.retain(|(voice, _)| is_named(voice, name));
    let exact = all.iter().find(|(voice, _)| voice.eq_ignore_ascii_case(name.trim()));
    let of = |fits: fn(&str, &str) -> bool| all.iter().find(|(_, l)| fits(l, language));
    exact.or_else(|| of(same)).or_else(|| of(near)).or(all.first()).map(|(voice, _)| (*voice).to_string())
}

fn linux(asked: &Asked, voice: &str, out: &Path) -> Told {
    let speed = (WORDS * asked.speed()).round().to_string();
    let out = out.to_string_lossy();
    let args = ["-v", voice, "-s", &speed, "-b", "1", "-w", &out, "--stdin"];
    Told { program: "espeak-ng", args: args.map(String::from).to_vec(), reads: asked.text.clone() }
}

/// What `espeak-ng` may call the voice: the one named, else the language's, as it is and in short.
fn linux_voices(asked: &Asked) -> Vec<String> {
    if !asked.voice.is_empty() {
        return vec![asked.voice.clone()];
    }
    let whole = asked.language.as_deref().unwrap_or("en").replace('_', "-").to_lowercase();
    let short = whole.split('-').next().unwrap_or_default().to_string();
    if short == whole { vec![whole] } else { vec![whole, short] }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn asked(voice: &str, language: &str) -> Asked {
        Asked {
            from: Some("system".into()),
            voice: voice.into(),
            language: Some(language.into()),
            text: "Tap 'Pay'; $(now) \"please\".".into(),
            ..Asked::default()
        }
    }

    #[test]
    fn what_is_said_is_read_and_never_a_part_of_the_command() {
        let (a, out) = (asked("Anna", "de-DE"), Path::new("out.wav"));
        for told in [windows(&a, out), mac(&a, "Anna", out), linux(&a, "de", out)] {
            assert!(told.reads.contains("Pay") && !told.args.iter().any(|x| x.contains("Pay")), "{told:?}");
        }
        assert_eq!(linux(&a, "de", out).args, ["-v", "de", "-s", "175", "-b", "1", "-w", "out.wav", "--stdin"]);
    }

    #[test]
    fn a_mac_speaks_a_language_with_a_voice_of_its_own() {
        let list = "Albert              en_US    # Hello! My name is Albert.\n\
                    Anna                de_DE    # Hallo! Ich heiße Anna.\n\
                    Daniel              en_GB    # Hello! My name is Daniel.\n\
                    Eddy (French (Canada)) fr_CA    # Bonjour!\n\
                    Samantha            en_US    # Hello! My name is Samantha.\n";
        let of = |l: &str| mac_voice(list, l);
        assert_eq!(of("en-US").as_deref(), Some("Samantha"));
        assert_eq!(of("en-GB").as_deref(), Some("Daniel"));
        assert_eq!(of("en").as_deref(), Some("Daniel"));
        assert_eq!(of("de-AT").as_deref(), Some("Anna"));
        assert_eq!(of("fr-FR").as_deref(), Some("Eddy (French (Canada))"), "an odd one, where there is no other");
        assert_eq!(of("nl"), None);
    }

    #[test]
    fn a_mac_is_asked_only_for_a_voice_it_has() {
        let list = "Anna                de_DE    # Hallo! Ich heiße Anna.\n\
                    Ava (Premium)       en_US    # Hello! My name is Ava.\n\
                    Eddy (German (Germany)) de_DE    # Hallo!\n\
                    Eddy (French (Canada)) fr_CA    # Bonjour!\n\
                    Eddy (French (France)) fr_FR    # Bonjour!\n";
        let of = |name: &str, language: &str| mac_named(list, name, language);
        assert_eq!(of("Anna", "de").as_deref(), Some("Anna"));
        assert_eq!(of("anna ", "en").as_deref(), Some("Anna"), "one for another language, asked for by name");
        assert_eq!(of("Ava", "en-US").as_deref(), Some("Ava (Premium)"));
        assert_eq!(of("Eddy", "fr-FR").as_deref(), Some("Eddy (French (France))"));
        assert_eq!(of("Eddy", "fr").as_deref(), Some("Eddy (French (Canada))"));
        assert_eq!(of("Eddy (German (Germany))", "fr").as_deref(), Some("Eddy (German (Germany))"));
        assert_eq!(of("Ann", "de"), None, "a part of a name is no name");
        assert_eq!(of("Nobody at all", "en-GB"), None);
    }

    #[test]
    fn espeak_takes_a_language_in_short_where_it_has_no_voice_for_the_whole() {
        assert_eq!(linux_voices(&asked("", "de_AT")), ["de-at", "de"]);
        assert_eq!(linux_voices(&asked("", "en")), ["en"]);
        assert_eq!(linux_voices(&asked("mb-de5", "de")), ["mb-de5"]);
    }
}
