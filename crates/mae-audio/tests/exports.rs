//! Exported files against the tempo map, sample by sample, and what an
//! export does with awkward names, damaged files and full disks.
#![allow(clippy::unwrap_used, clippy::panic)]

use mae_audio::export::{plan, run, Report};
use mae_core::export::{Channel, Content, Cut, Preset, Side};
use mae_core::show::{Cue, FrameRate, Show, Song, Stem, Tempo, TempoMode};
use std::path::Path;
use std::sync::atomic::AtomicBool;

const RATE: u32 = 48_000;

fn tempo(bar: u32, bpm: f64, beats: u32, unit: u32, ramp: bool) -> Tempo {
    Tempo {
        bar,
        bpm,
        beats,
        unit,
        ramp,
    }
}

fn song(id: u64, title: &str, bars: u32) -> Song {
    Song {
        id,
        title: title.into(),
        bars,
        count_in: 0,
        ..Song::default()
    }
}

fn show(songs: Vec<Song>) -> Show {
    Show {
        name: "Tour".into(),
        songs,
        ..Show::default()
    }
}

fn export(show: &Show, dir: &Path) -> (Report, Vec<String>) {
    let pick: Vec<u64> = show.songs.iter().map(|s| s.id).collect();
    let (files, problems) = plan(show, dir, &pick, show.rate);
    let go = AtomicBool::new(false);
    let r = run(&show.export, files, &dir.join("out"), &go, |_, _| {}).unwrap();
    (r, problems)
}

/// A WAV file as channels.
fn read(path: &Path) -> Vec<Vec<f32>> {
    let mut r = hound::WavReader::open(path).unwrap();
    let ch = usize::from(r.spec().channels);
    let mut out = vec![Vec::new(); ch];
    for (i, s) in r.samples::<i32>().enumerate() {
        out[i % ch].push(s.unwrap() as f32 / 8_388_607.0);
    }
    out
}

/// Where sounds begin: something after at least 5 ms of silence. A click's
/// first sample is 0, so what is seen is the one after.
fn starts(x: &[f32]) -> Vec<u64> {
    let mut v = Vec::new();
    let mut quiet = usize::MAX / 2;
    for (i, s) in x.iter().enumerate() {
        if *s != 0.0 {
            if quiet > 240 {
                v.push(i as u64 - 1);
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    v
}

/// The beats of a tempo map worked out another way: many small steps through
/// the quarter notes, the tempo linear in them while it glides.
fn by_steps(map: &[Tempo], bars: u32) -> Vec<f64> {
    let mut out = Vec::new();
    let mut t = 0.0;
    for (k, e) in map.iter().enumerate() {
        let to = map.get(k + 1).map_or(bars + 1, |n| n.bar);
        let beat = 4.0 / f64::from(e.unit);
        let beats = (to - e.bar) * e.beats;
        let all = f64::from(beats) * beat;
        let next = map.get(k + 1).filter(|_| e.ramp).map_or(e.bpm, |n| n.bpm);
        for b in 0..beats {
            out.push(t);
            const N: usize = 400;
            let h = beat / N as f64;
            for i in 0..N {
                let q = f64::from(b) * beat + (i as f64 + 0.5) * h;
                t += 60.0 / (e.bpm + (next - e.bpm) * q / all) * h;
            }
        }
    }
    out
}

fn on_their_samples(got: &[u64], want: &[f64], what: &str) {
    assert_eq!(got.len(), want.len(), "{what}: clicks");
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        let w = w * f64::from(RATE);
        assert!(
            (*g as f64 - w).abs() <= 1.0,
            "{what}, beat {i}: {g} for {w}"
        );
    }
}

#[test]
fn clicks_are_on_the_tempo_map() {
    let dir = tempfile::tempdir().unwrap();
    let maps: [(&str, Vec<Tempo>, u32); 5] = [
        ("constant", vec![tempo(1, 127.3, 4, 4, false)], 150),
        (
            "changes and odd meters",
            vec![
                tempo(1, 93.7, 7, 8, false),
                tempo(9, 141.0, 5, 4, false),
                tempo(20, 60.0, 3, 2, false),
                tempo(24, 97.0, 11, 16, false),
            ],
            40,
        ),
        (
            "glides",
            vec![
                tempo(1, 80.0, 4, 4, true),
                tempo(9, 160.0, 6, 8, true),
                tempo(17, 71.5, 3, 4, false),
            ],
            24,
        ),
        ("very slow", vec![tempo(1, 20.0, 4, 4, false)], 4),
        ("very fast", vec![tempo(1, 400.0, 4, 4, false)], 60),
    ];
    for (name, map, bars) in maps {
        let mut s = song(1, name, bars);
        s.tempo = map.clone();
        let (r, problems) = export(&show(vec![s]), dir.path());
        assert!(problems.is_empty() && r.problems.is_empty());
        let x = read(&r.files[0]);
        on_their_samples(&starts(&x[0]), &by_steps(&map, bars), name);
        assert!(x[1].iter().all(|s| *s == 0.0), "{name}: no cues");
    }
}

#[test]
fn count_in_and_announcements_are_in_place() {
    let dir = tempfile::tempdir().unwrap();
    wav(&dir.path().join("say.wav"), 48_000, 1, 4800, |_| 0.25);
    let mut s = song(1, "Song", 8);
    s.count_in = 2;
    s.tempo = vec![tempo(1, 100.0, 3, 4, false)];
    s.cues = vec![Cue {
        bar: 5,
        beat: 2,
        audio: "say.wav".into(),
        lead_beats: 4,
        ..Cue::default()
    }];
    let (r, _) = export(&show(vec![s]), dir.path());
    let x = read(&r.files[0]);
    // Two bars of count-in, then eight: 30 beats of 0.6 s.
    let want: Vec<f64> = (0..30).map(|b| f64::from(b) * 0.6).collect();
    on_their_samples(&starts(&x[0]), &want, "count-in");
    // Bar 5 beat 2 is beat 19 (from 0) with the count-in; four before: 15.
    let say = starts(&x[1]);
    assert_eq!(say.len(), 1);
    assert!(
        (say[0] as f64 + 1.0 - 15.0 * 0.6 * 48_000.0).abs() <= 1.0,
        "{say:?}"
    );
}

#[test]
fn free_beats_are_where_the_band_played_them() {
    let dir = tempfile::tempdir().unwrap();
    wav(&dir.path().join("song.wav"), 48_000, 2, 48_000 * 12, |_| {
        0.0
    });
    let mut s = song(1, "Free", 0);
    s.mode = TempoMode::Free;
    s.beats = vec![1.013, 1.52, 2.041, 2.533, 3.07, 3.55, 4.1, 4.62];
    s.stems = vec![Stem {
        id: 1,
        file: "song.wav".into(),
        role: "Song".into(),
        ..Stem::default()
    }];
    let beats = s.beats.clone();
    let (r, problems) = export(&show(vec![s]), dir.path());
    assert!(problems.is_empty(), "{problems:?}");
    let got = starts(&read(&r.files[0])[0]);
    on_their_samples(&got[..beats.len()], &beats, "free");
}

fn wav(path: &Path, rate: u32, ch: u16, frames: u32, f: impl Fn(u32) -> f32) {
    let spec = hound::WavSpec {
        channels: ch,
        sample_rate: rate,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..frames {
        for _ in 0..ch {
            w.write_sample((f(i) * 8_388_607.0) as i32).unwrap();
        }
    }
    w.finalize().unwrap();
}

fn loudest(x: &[f32]) -> usize {
    (0..x.len())
        .max_by(|a, b| x[*a].abs().total_cmp(&x[*b].abs()))
        .unwrap()
}

#[test]
fn stems_of_any_rate_length_and_width_stay_with_the_click() {
    let dir = tempfile::tempdir().unwrap();
    // A single loud sample 1.5 s into each file.
    let files: [(&str, u32, u16, u32); 5] = [
        ("a.wav", 44_100, 1, 3),
        ("b.wav", 48_000, 2, 2),
        ("c.wav", 96_000, 6, 5),
        ("d.wav", 22_050, 2, 2),
        ("e.wav", 88_200, 1, 4),
    ];
    let mut s = song(1, "Song", 1);
    s.start_secs = 0.75;
    let mut channels = Vec::new();
    for (i, (name, rate, ch, secs)) in files.iter().enumerate() {
        let hit = rate * 3 / 2;
        wav(&dir.path().join(name), *rate, *ch, rate * secs, |i| {
            if i == hit {
                0.9
            } else {
                0.0
            }
        });
        s.stems.push(Stem {
            id: i as u64 + 1,
            file: name.to_string(),
            role: name.to_string(),
            offset_secs: 0.1 * i as f64,
            ..Stem::default()
        });
        channels.push(Channel {
            name: name.to_string(),
            content: Content::Stems {
                role: name.to_string(),
                side: Side::Right,
                no_click: false,
            },
            gain_db: 0.0,
        });
    }
    channels.push(Channel::default());
    let mut show = show(vec![s]);
    show.export.channels = channels;
    let (r, problems) = export(&show, dir.path());
    assert!(problems.is_empty() && r.problems.is_empty(), "{problems:?}");
    let x = read(&r.files[0]);
    for i in 0..files.len() {
        let want = (1.5 + 0.1 * i as f64) * 48_000.0;
        let got = loudest(&x[i]) as f64;
        assert!(
            (got - want).abs() <= 1.0,
            "{}: {got} for {want}",
            files[i].0
        );
    }
    // Bar 1 at 0.75 s of the audio; the longest stem sets the length (5.2 s).
    assert_eq!(starts(&x[5])[0], 36_000);
    assert_eq!(x[5].len(), 48_000 * 52 / 10);
}

#[test]
fn songs_of_a_setlist_start_on_their_timecode_frame() {
    let dir = tempfile::tempdir().unwrap();
    for rate in [
        FrameRate::F23976,
        FrameRate::F24,
        FrameRate::F25,
        FrameRate::F2997Df,
        FrameRate::F2997Ndf,
        FrameRate::F30,
    ] {
        let mut songs = Vec::new();
        for (i, bpm) in [97.3, 131.0, 66.6].into_iter().enumerate() {
            let mut s = song(i as u64 + 1, "Song", 5);
            s.tempo = vec![tempo(1, bpm, 4, 4, false)];
            songs.push(s);
        }
        let mut show = show(songs);
        show.rate = rate;
        show.export.cut = Cut::Setlist;
        show.export.gap_secs = 1.234;
        let (r, _) = export(&show, dir.path());
        let clicks = starts(&read(&r.files[0])[0]);
        assert_eq!(clicks.len(), 60);
        let (num, den) = rate.rational();
        let mut before = 0.0;
        for (i, (_, p)) in r.songs.iter().enumerate() {
            let at = p.frames as f64 * den as f64 / num as f64;
            let got = clicks[i * 20] as f64 / 48_000.0;
            assert!(
                (got - at).abs() <= 1.0 / 48_000.0,
                "{rate:?} {i}: {got} {at}"
            );
            if i > 0 {
                let gap = at - before;
                assert!((1.234..1.234 + 1.0 / 20.0).contains(&gap), "{gap}");
            }
            before = at + p.secs;
        }
    }
}

// ------------------------------------------------------- what went wrong

fn names(r: &Report) -> Vec<String> {
    r.files
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

fn distinct(r: &Report) {
    let mut n: Vec<String> = names(r).iter().map(|n| n.to_lowercase()).collect();
    n.sort();
    n.dedup();
    assert_eq!(n.len(), r.files.len(), "{:?}", names(r));
    assert!(r.files.iter().all(|f| f.is_file()));
}

#[test]
fn channels_with_the_same_name_get_files_of_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut show = show(vec![song(1, "Song", 2)]);
    show.export.split = true;
    show.export.channels = Preset::Stereo.channels();
    show.export.channels[0].name = "Out".into();
    show.export.channels[1].name = "out".into();
    let (r, _) = export(&show, dir.path());
    distinct(&r);
    // The click is in the first one.
    assert_eq!(starts(&read(&r.files[0])[0]).len(), 8);
    assert!(read(&r.files[1])[0].iter().all(|s| *s == 0.0));
}

#[test]
fn long_titles_keep_their_channel_names() {
    let dir = tempfile::tempdir().unwrap();
    let title = "Ein sehr langer Titel für ein sehr langes Stück ".repeat(6);
    let mut show = show(vec![song(1, &title, 1), song(2, &"夜".repeat(130), 1)]);
    show.export.split = true;
    let (r, _) = export(&show, dir.path());
    distinct(&r);
    for (n, ch) in names(&r).iter().zip(["Click", "Cues", "Click", "Cues"]) {
        assert!(n.ends_with(&format!(" - {ch}.wav")), "{n}");
    }
}

#[test]
fn songs_with_the_same_number_and_title_are_both_there() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = song(1, "Reprise", 1);
    let mut b = song(2, "reprise", 3);
    a.number = "5".into();
    b.number = "5".into();
    let (r, _) = export(&show(vec![a, b]), dir.path());
    distinct(&r);
    assert_eq!(starts(&read(&r.files[0])[0]).len(), 4);
    assert_eq!(starts(&read(&r.files[1])[0]).len(), 12);
}

#[test]
fn a_file_too_large_for_wav_is_refused_beforehand() {
    let dir = tempfile::tempdir().unwrap();
    let mut show = show(vec![song(1, "Song", 1)]);
    show.export.channels = Preset::Rig.channels();
    let (mut files, _) = plan(&show, dir.path(), &[1], FrameRate::F25);
    // 70 minutes, 8 channels of 24 bit.
    files[0].parts[0].len = 70 * 60 * 48_000;
    let stop = AtomicBool::new(true);
    let out = dir.path().join("out");
    let e = run(&show.export, files.clone(), &out, &stop, |_, _| {}).unwrap_err();
    assert!(e.contains("4 GB"), "{e}");
    // Split into files of one channel each it fits.
    show.export.split = true;
    let e = run(&show.export, files, &out, &stop, |_, _| {}).unwrap_err();
    assert_eq!(e, "Export stopped");
}

#[test]
fn a_missing_announcement_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = song(1, "Song", 4);
    s.cues = vec![Cue {
        bar: 2,
        text: "Verse".into(),
        audio: "Announcements/Verse.wav".into(),
        ..Cue::default()
    }];
    let (r, mut problems) = export(&show(vec![s]), dir.path());
    problems.extend(r.problems);
    assert!(
        problems.iter().any(|p| p.contains("Verse.wav")),
        "{problems:?}"
    );
    assert_eq!(r.files.len(), 1, "the rest is exported");
}

#[test]
fn a_file_that_cannot_be_finished_leaves_nothing_half_done() {
    let dir = tempfile::tempdir().unwrap();
    let mut show = show(vec![song(1, "Song", 1)]);
    show.export.split = true;
    let out = dir.path().join("out");
    // A folder is in the way of the first file.
    std::fs::create_dir_all(out.join("1 Song - Click.wav/x")).unwrap();
    let (files, _) = plan(&show, dir.path(), &[1], FrameRate::F25);
    let go = AtomicBool::new(false);
    assert!(run(&show.export, files, &out, &go, |_, _| {}).is_err());
    let left: Vec<_> = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".part"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

fn mp3(path: &Path, kbps: u32, secs: u32, f: impl Fn(u32) -> f32) {
    let mut w = mae_audio::mp3::Writer::create(path, 1, 44_100, kbps).unwrap();
    for i in 0..44_100 * secs {
        w.push(&[f(i)]).unwrap();
    }
    w.finish().unwrap();
}

/// Starts of the MPEG frames (after the tag frame).
fn mpeg_frames(b: &[u8]) -> Vec<usize> {
    const KBPS: [usize; 15] = [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    let mut v = Vec::new();
    let mut i = 0;
    while i + 4 < b.len() {
        if b[i] != 0xFF || b[i + 1] & 0xE0 != 0xE0 {
            i += 1;
            continue;
        }
        v.push(i);
        let k = KBPS[usize::from(b[i + 2] >> 4).min(14)];
        i += 144_000 * k / 44_100 + usize::from(b[i + 2] >> 1 & 1);
    }
    v
}

/// A beep one and a half seconds before the end.
fn late_beep(secs: u32) -> impl Fn(u32) -> f32 {
    let at = 44_100 * secs - 66_150;
    move |i| match i.checked_sub(at) {
        Some(d) if d < 4410 => 0.8 * (d as f32 * 0.14).sin(),
        _ => 0.0,
    }
}

fn first_loud(x: &[f32]) -> usize {
    x.iter().position(|s| s.abs() > 0.2).unwrap()
}

#[test]
fn a_damaged_spot_does_not_move_the_rest_of_the_song() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mp3");
    mp3(&path, 128, 6, late_beep(6));
    let whole = mae_audio::decode::read_all(&path, 44_100, 60.0).unwrap().1;
    let mut b = std::fs::read(&path).unwrap();
    let f = mpeg_frames(&b);
    // Twenty frames in the middle: the headers stay, what is in them goes.
    for k in 60..80 {
        for x in &mut b[f[k] + 4..f[k + 1]] {
            *x = 0xFF;
        }
    }
    std::fs::write(&path, b).unwrap();
    let damaged = mae_audio::decode::read_all(&path, 44_100, 60.0).unwrap().1;
    let (a, b) = (first_loud(&whole), first_loud(&damaged));
    assert!(a.abs_diff(b) < 30, "the beep moved from {a} to {b}");
}

#[test]
fn an_mp3_that_does_not_say_its_length_is_not_cut_off() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a.mp3"), dir.path().join("b.mp3"));
    mp3(&a, 320, 4, |i| 0.3 * (i as f32 * 0.05).sin());
    mp3(&b, 96, 20, late_beep(20));
    // Without the tag frames: a file of changing bit rate that says nothing.
    let mut all = Vec::new();
    for p in [&a, &b] {
        let x = std::fs::read(p).unwrap();
        all.extend_from_slice(&x[mpeg_frames(&x)[1]..]);
    }
    std::fs::write(dir.path().join("vbr.mp3"), all).unwrap();
    let mut s = song(1, "Song", 0);
    s.stems = vec![Stem {
        id: 1,
        file: "vbr.mp3".into(),
        ..Stem::default()
    }];
    let (r, problems) = export(&show(vec![s]), dir.path());
    assert!(problems.is_empty(), "{problems:?}");
    let secs = r.songs[0].1.secs;
    // Without the first frame of each file: up to 52 ms less.
    assert!((23.94..24.5).contains(&secs), "{secs}");
}

#[test]
fn a_wav_that_was_cut_off_is_as_long_as_what_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.wav");
    wav(&path, 48_000, 2, 48_000 * 10, |i| {
        0.3 * (i as f32 * 0.05).sin()
    });
    let b = std::fs::read(&path).unwrap();
    // A copy that broke off after three seconds.
    std::fs::write(&path, &b[..68 + 3 * 48_000 * 6]).unwrap();
    let mut s = song(1, "Song", 0);
    s.stems = vec![Stem {
        id: 1,
        file: "a.wav".into(),
        ..Stem::default()
    }];
    let (r, _) = export(&show(vec![s]), dir.path());
    let secs = r.songs[0].1.secs;
    assert!((2.9..3.1).contains(&secs), "{secs}");
}

#[test]
fn preview_from_the_middle_is_there_at_once() {
    let dir = tempfile::tempdir().unwrap();
    wav(&dir.path().join("a.wav"), 44_100, 2, 44_100 * 60, |i| {
        0.3 * (i as f32 * 0.05).sin()
    });
    let mut s = song(1, "Song", 0);
    s.stems = vec![Stem {
        id: 1,
        file: "a.wav".into(),
        ..Stem::default()
    }];
    let show = show(vec![s]);
    let mut sounds = mae_audio::export::Sounds::new(dir.path(), RATE);
    let part = mae_audio::export::part(&show, &show.songs[0], &mut sounds).unwrap();
    // The engine follows the timecode on the thread that starts it.
    let t = std::time::Instant::now();
    let (_rx, feed) = mae_audio::preview::start(part, RATE, 55 * 48_000, 1.0, 1.0).unwrap();
    let ms = t.elapsed().as_millis();
    assert!(ms < 50, "{ms} ms");
    assert_eq!(feed.frames, 5 * 48_000);
}
