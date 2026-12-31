//! Chapters in an MP4, in both of the forms players read: the `chpl` box (VLC and most others), and
//! a track of text that the picture's names as its chapters (QuickTime and Apple's players). They are
//! put into a finished file, since muxide writes only the first, and in the wrong unit. The layouts
//! are those FFmpeg writes.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

/// A part of the video: when it starts, in seconds, and what it is called.
#[derive(Debug, Clone, PartialEq)]
pub struct Chapter {
    pub at: f64,
    pub title: String,
}

/// The chapter track's own unit of time: a millisecond.
const UNIT: f64 = 1000.0;

/// Puts `chapters` into the MP4 at `path`, `seconds` long: how many bytes it is then.
pub(crate) fn add(path: &Path, chapters: &[Chapter], seconds: f64) -> Result<u64, String> {
    let said = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut file = File::open(path).map_err(said)?;
    let whole = file.metadata().map_err(said)?.len();
    let chapters = in_order(chapters, seconds);
    if chapters.is_empty() {
        return Ok(whole);
    }
    let (at, size) = moov_in(&mut file, whole).map_err(said)?.ok_or("an MP4 with no moov box")?;
    let mut old = vec![0; usize::try_from(size).map_err(|e| e.to_string())?];
    file.seek(SeekFrom::Start(at)).and_then(|_| file.read_exact(&mut old)).map_err(said)?;
    let old = old.get(8..).unwrap_or_default();

    let samples: Vec<Vec<u8>> = chapters.iter().map(|c| sample(&c.title)).collect();
    let text = boxed(b"mdat", &[&samples.concat()]);
    // Once for its length, which says how far what comes after it moves, and once with that known.
    let longer = moov(old, &chapters, seconds, &samples, 0, (at, 0))?.len() as u64;
    let by = longer + text.len() as u64 - size;
    let new = moov(old, &chapters, seconds, &samples, at + longer + 8, (at, by))?;

    let part = path.with_extension("chapters.part");
    let written = (|| {
        let mut out = std::io::BufWriter::new(File::create(&part)?);
        file.seek(SeekFrom::Start(0))?;
        std::io::copy(&mut Read::by_ref(&mut file).take(at), &mut out)?;
        out.write_all(&new)?;
        out.write_all(&text)?;
        file.seek(SeekFrom::Start(at + size))?;
        std::io::copy(&mut file, &mut out)?;
        out.flush()
    })();
    drop(file);
    let written = written.and_then(|()| std::fs::rename(&part, path)).map_err(said);
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written.map(|()| whole + by)
}

/// Each with some length to it, the first from the video's start, as a track has no gap before it.
fn in_order(chapters: &[Chapter], seconds: f64) -> Vec<Chapter> {
    let mut out: Vec<Chapter> = Vec::new();
    for c in chapters.iter().filter(|c| c.at < seconds && !c.title.trim().is_empty()) {
        match out.last_mut() {
            None => out.push(Chapter { at: 0.0, title: c.title.clone() }),
            Some(last) if c.at - last.at < 1.0 / UNIT => last.title = c.title.clone(),
            Some(_) => out.push(c.clone()),
        }
    }
    out
}

/// The `moov` box: where it starts, and how long it is.
fn moov_in(file: &mut File, whole: u64) -> std::io::Result<Option<(u64, u64)>> {
    let mut at = 0;
    while at + 8 <= whole {
        file.seek(SeekFrom::Start(at))?;
        let mut head = [0; 16];
        file.read_exact(&mut head[..8])?;
        let size = match be(&head, 0) {
            0 => whole - at,
            1 => {
                file.read_exact(&mut head[8..])?;
                be(&head, 8) << 32 | be(&head, 12)
            }
            size => size,
        };
        if &head[4..8] == b"moov" {
            return Ok(Some((at, size)));
        }
        at += size.max(8);
    }
    Ok(None)
}

/// The `moov` box anew: the chapters named by the picture's track, in a track of their own whose text
/// is at `text`, and in `udta`. What a track has after `moved.0` in the file is `moved.1` further on.
fn moov(
    old: &[u8],
    chapters: &[Chapter],
    seconds: f64,
    samples: &[Vec<u8>],
    text: u64,
    moved: (u64, u64),
) -> Result<Vec<u8>, String> {
    let parts = boxes(old)?;
    let tracks = parts.iter().filter(|(kind, _)| *kind == b"trak");
    let ids: Vec<u64> = tracks.map(|(_, t)| track_id(t)).collect::<Result<_, _>>()?;
    let id = ids.into_iter().max().ok_or("an MP4 with no track")? + 1;
    let mut out = Vec::new();
    let mut length = 0;
    let mut udta = boxed(b"chpl", &[&list(chapters)]);
    for (kind, body) in parts {
        match kind {
            b"mvhd" => {
                let mut head = body.to_vec();
                // Its unit and its length, which are further in where times are 8 bytes; its last word
                // is the next track's number.
                let unit = if head.first() == Some(&1) { 20 } else { 12 };
                length = (seconds * be(&head, unit) as f64).round() as u64;
                let last = head.len().saturating_sub(4);
                put(&mut head, last, id + 1)?;
                out.extend(boxed(kind, &[&head]));
            }
            b"trak" => {
                let mut track = body.to_vec();
                shift(&mut track, moved)?;
                out.extend(if is_picture(body)? { naming(&track, id)? } else { boxed(kind, &[&track]) });
            }
            b"udta" => udta = [body, &udta].concat(),
            _ => out.extend(boxed(kind, &[body])),
        }
    }
    out.extend(track(id, length, chapters, seconds, samples, text)?);
    out.extend(boxed(b"udta", &[&udta]));
    Ok(boxed(b"moov", &[&out]))
}

/// The picture's track with a reference to the chapters'.
fn naming(track: &[u8], id: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for (kind, body) in boxes(track)? {
        if kind == b"mdia" {
            out.extend(boxed(b"tref", &[&boxed(b"chap", &[&word(id)?])]));
        }
        out.extend(boxed(kind, &[body]));
    }
    Ok(boxed(b"trak", &[&out]))
}

fn is_picture(track: &[u8]) -> Result<bool, String> {
    let Some(media) = child(track, b"mdia")? else { return Ok(false) };
    Ok(child(media, b"hdlr")?.and_then(|h| h.get(8..12)) == Some(b"vide"))
}

fn track_id(track: &[u8]) -> Result<u64, String> {
    let head = child(track, b"tkhd")?.ok_or("a track with no header")?;
    Ok(be(head, if head.first() == Some(&1) { 20 } else { 12 }))
}

/// Moves where a track's samples are said to be, for those after `from` in the file.
fn shift(track: &mut [u8], (from, by): (u64, u64)) -> Result<(), String> {
    let mut at = 0;
    while at + 8 <= track.len() {
        let end = at + size(track, at)?;
        let kind = [track[at + 4], track[at + 5], track[at + 6], track[at + 7]];
        let body = &mut track[at + 8..end];
        match &kind {
            b"mdia" | b"minf" | b"stbl" => shift(body, (from, by))?,
            b"stco" => {
                for i in (8..body.len()).step_by(4) {
                    let offset = be(body, i);
                    if offset >= from {
                        put(body, i, offset + by)?;
                    }
                }
            }
            b"co64" => {
                for i in (8..body.len()).step_by(8) {
                    let offset = be(body, i) << 32 | be(body, i + 4);
                    if let Some(b) = body.get_mut(i..i + 8).filter(|_| offset >= from) {
                        b.copy_from_slice(&(offset + by).to_be_bytes());
                    }
                }
            }
            _ => {}
        }
        at = end;
    }
    Ok(())
}

/// `chpl`'s list: at most 255, each with its time in units of 100 nanoseconds and at most 255 bytes.
fn list(chapters: &[Chapter]) -> Vec<u8> {
    let chapters = &chapters[..chapters.len().min(255)];
    // Version 1, no flags, and a word that is always 0.
    let mut out = vec![1, 0, 0, 0, 0, 0, 0, 0, chapters.len() as u8];
    for c in chapters {
        let title = fitting(&c.title, 255);
        out.extend(((c.at * 1e7).round() as u64).to_be_bytes());
        out.push(title.len() as u8);
        out.extend(title.as_bytes());
    }
    out
}

/// A title as the track holds it: how many bytes, those, and that they are UTF-8.
fn sample(title: &str) -> Vec<u8> {
    let title = fitting(title, 1000);
    let mut out = (title.len() as u16).to_be_bytes().to_vec();
    out.extend(title.as_bytes());
    out.extend(boxed(b"encd", &[&[0, 0, 1, 0]]));
    out
}

/// As much of `s` as fits in `most` bytes, no letter cut.
fn fitting(s: &str, most: usize) -> &str {
    let mut end = s.len().min(most);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// The track of the chapters' titles, not one to be shown: each lasts until the next. `length` is the
/// video's in the file's own unit, `text` where in the file the titles are.
fn track(
    id: u64,
    length: u64,
    chapters: &[Chapter],
    seconds: f64,
    samples: &[Vec<u8>],
    text: u64,
) -> Result<Vec<u8>, String> {
    let at = |s: f64| (s * UNIT).round() as u64;
    let ends = chapters.iter().skip(1).map(|c| at(c.at)).chain([at(seconds)]);
    let lasts: Vec<u64> = chapters.iter().zip(ends).map(|(c, end)| end.saturating_sub(at(c.at))).collect();
    let words = |v: &[u64]| v.iter().try_fold(Vec::new(), |out, w| Ok::<_, String>([out, word(*w)?.to_vec()].concat()));
    let n = samples.len() as u64;
    // Its flags say it is in the video, and not that it is on: a track that is on is subtitles.
    let head = words(&[6, 0, 0, id, 0, length, 0, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000, 0, 0])?;
    // The last word is the language, `und`.
    let time = words(&[0, 0, 0, UNIT as u64, at(seconds), 0x55C4_0000])?;
    let mut kind = [&words(&[0, 0])?[..], b"text", &[0; 12], b"Chapters\0"].concat();
    kind.shrink_to_fit();
    let general = boxed(b"gmin", &[&words(&[0, 0x0040_8000, 0x8000_8000, 0])?]);
    // What QuickTime asks for; nobody says what is in it.
    let of_text = [&[0, 1][..], &words(&[0, 0, 0, 1, 0, 0, 0, 0x4000])?, &[0, 0]].concat();
    let header = boxed(b"gmhd", &[&general, &boxed(b"text", &[&of_text])]);
    // Its text is in this file.
    let here = boxed(b"dinf", &[&boxed(b"dref", &[&words(&[0, 1])?, &boxed(b"url ", &[&word(1)?])])]);
    let mut looks = vec![0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1];
    looks.extend([0; 6 + 8 + 4]);
    looks.extend([0, 1, 0, 0, 0, 0, 0, 0]);
    looks.extend(boxed(b"ftab", &[&[0, 1, 0, 1, 0]]));
    let each = lasts.iter().flat_map(|l| [1, *l]);
    let sizes = samples.iter().map(|s| s.len() as u64);
    let table = boxed(
        b"stbl",
        &[
            &boxed(b"stsd", &[&words(&[0, 1])?, &boxed(b"text", &[&looks])]),
            &boxed(b"stts", &[&words(&[0, n].into_iter().chain(each).collect::<Vec<_>>())?]),
            &boxed(b"stsc", &[&words(&[0, 1, 1, n, 1])?]),
            &boxed(b"stsz", &[&words(&[0, 0, n].into_iter().chain(sizes).collect::<Vec<_>>())?]),
            &boxed(b"stco", &[&words(&[0, 1, text])?]),
        ],
    );
    let media = boxed(
        b"mdia",
        &[&boxed(b"mdhd", &[&time]), &boxed(b"hdlr", &[&kind]), &boxed(b"minf", &[&header, &here, &table])],
    );
    Ok(boxed(b"trak", &[&boxed(b"tkhd", &[&head]), &media]))
}

/// A box's name, and what it holds.
type Part<'a> = (&'a [u8; 4], &'a [u8]);

/// The boxes in `bytes`.
fn boxes(bytes: &[u8]) -> Result<Vec<Part<'_>>, String> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 8 <= bytes.len() {
        let end = at + size(bytes, at)?;
        let kind = bytes[at + 4..at + 8].try_into().map_err(|_| "a box with no name")?;
        out.push((kind, &bytes[at + 8..end]));
        at = end;
    }
    Ok(out)
}

/// The length of the box at `at`, which is all there.
fn size(bytes: &[u8], at: usize) -> Result<usize, String> {
    let size = be(bytes, at) as usize;
    if size < 8 || at + size > bytes.len() { Err("an MP4 whose boxes make no sense".into()) } else { Ok(size) }
}

fn child<'a>(bytes: &'a [u8], kind: &[u8; 4]) -> Result<Option<&'a [u8]>, String> {
    Ok(boxes(bytes)?.into_iter().find(|(k, _)| *k == kind).map(|(_, body)| body))
}

fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let size = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut out = Vec::with_capacity(size);
    out.extend((size as u32).to_be_bytes());
    out.extend(kind);
    parts.iter().for_each(|p| out.extend(*p));
    out
}

/// The word at `at`; 0 past the end.
fn be(bytes: &[u8], at: usize) -> u64 {
    let word = bytes.get(at..at + 4).and_then(|b| b.try_into().ok()).unwrap_or_default();
    u64::from(u32::from_be_bytes(word))
}

fn word(v: u64) -> Result<[u8; 4], String> {
    u32::try_from(v).map(u32::to_be_bytes).map_err(|_| "a video too long, or too large, for chapters".into())
}

fn put(bytes: &mut [u8], at: usize, v: u64) -> Result<(), String> {
    let v = word(v)?;
    bytes.get_mut(at..at + 4).ok_or("an MP4 whose boxes make no sense")?.copy_from_slice(&v);
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn named(titles: &[(f64, &str)]) -> Vec<Chapter> {
        titles.iter().map(|(at, t)| Chapter { at: *at, title: (*t).into() }).collect()
    }

    /// The bytes each of a file's tracks finds at the first place it is said to have something.
    fn starts(file: &[u8]) -> Vec<Vec<u8>> {
        let moov = child(file, b"moov").unwrap().unwrap();
        let tracks = boxes(moov).unwrap().into_iter().filter(|(k, _)| *k == b"trak");
        let first = |t: &[u8]| {
            let table = [b"mdia", b"minf", b"stbl", b"stco"].iter().fold(t, |b, k| child(b, k).unwrap().unwrap());
            let at = be(table, 8) as usize;
            file[at..at + 24].to_vec()
        };
        tracks.map(|(_, t)| first(t)).collect()
    }

    fn video(path: &Path) {
        let mut mp4 = crate::Mp4::new(File::create(path).unwrap(), 64, 48, 10).unwrap();
        for i in 0..30u32 {
            let rgb: Vec<u8> = (0..64 * 48 * 3).map(|p| (p * 7 + i * 31) as u8).collect();
            mp4.push(&rgb, f64::from(i) / 10.0).unwrap();
        }
        mp4.finish().unwrap();
    }

    #[test]
    fn chapters_go_in_and_the_picture_is_still_found() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        video(&path);
        let before = std::fs::read(&path).unwrap();
        let chapters = named(&[(0.0, "Signing in"), (1.25, "Tippe auf „Öffnen“."), (2.5, "Fertig")]);
        let bytes = add(&path, &chapters, 3.0).unwrap();
        let after = std::fs::read(&path).unwrap();
        assert_eq!(bytes, after.len() as u64);
        assert_eq!(starts(&after)[0], starts(&before)[0], "the picture's first bytes, further on");
        let text = &starts(&after)[1];
        assert_eq!((be(text, 0) >> 16, &text[2..12]), (10, &b"Signing in"[..]));

        let moov = child(&after, b"moov").unwrap().unwrap();
        let list = child(child(moov, b"udta").unwrap().unwrap(), b"chpl").unwrap().unwrap();
        assert_eq!(list[8], 3);
        // 1.25 s, in units of 100 ns, after the first's 9 bytes and 10 letters.
        assert_eq!(list[28..36], 12_500_000u64.to_be_bytes());
        let tracks: Vec<_> = boxes(moov).unwrap().into_iter().filter(|(k, _)| *k == b"trak").map(|(_, t)| t).collect();
        let names = child(child(tracks[0], b"tref").unwrap().unwrap(), b"chap").unwrap().unwrap();
        assert_eq!(be(names, 0), track_id(tracks[1]).unwrap(), "the picture's track names the chapters'");
        assert_eq!(child(tracks[1], b"tkhd").unwrap().unwrap()[3] & 1, 0, "one that is on is shown as subtitles");
        let mvhd = child(moov, b"mvhd").unwrap().unwrap();
        assert_eq!(be(mvhd, mvhd.len() - 4), track_id(tracks[1]).unwrap() + 1);
        let table = [b"mdia", b"minf", b"stbl", b"stts"].iter().fold(tracks[1], |b, k| child(b, k).unwrap().unwrap());
        let lasts: Vec<u64> = (0..3).map(|i| be(table, 12 + 8 * i)).collect();
        assert_eq!(lasts, [1250, 1250, 500]);
    }

    #[test]
    fn chapters_with_no_name_or_no_length_are_none() {
        let c = named(&[(0.4, "One"), (1.0, " "), (2.0, "Two"), (2.0, "Three"), (9.0, "Past the end")]);
        assert_eq!(in_order(&c, 5.0), named(&[(0.0, "One"), (2.0, "Three")]));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        video(&path);
        let before = std::fs::read(&path).unwrap();
        add(&path, &[], 3.0).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn a_long_title_is_cut_between_letters() {
        let long = "ä".repeat(200);
        assert_eq!(fitting(&long, 255).len(), 254);
        assert_eq!(list(&named(&[(0.0, &long)]))[17], 254);
        assert_eq!(list(&vec![Chapter { at: 0.0, title: "x".into() }; 300])[8], 255);
    }

    #[test]
    fn what_is_no_mp4_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        std::fs::write(&path, b"\0\0\0\x10moov\xff\xff\xff\xfftrak").unwrap();
        let e = add(&path, &named(&[(0.0, "One")]), 3.0).unwrap_err();
        assert!(e.contains("make no sense"), "{e}");
    }
}
