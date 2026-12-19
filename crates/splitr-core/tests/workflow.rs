use splitr_core::{
    audio,
    history::{self, Outcome, Record},
    models, separation,
    settings::{Format, Settings},
};
use std::{path::Path, process::Command};

fn tone(path: &Path, sample_rate: &str, channels: &str, codec: &str) {
    let output = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.25",
            "-ar",
            sample_rate,
            "-ac",
            channels,
            "-c:a",
            codec,
        ])
        .arg(path)
        .output()
        .expect("FFmpeg is a test dependency");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test]
async fn probes_generated_mono_and_stereo_audio() {
    let directory = tempfile::tempdir().unwrap();
    for (name, rate, channels, codec) in [
        ("direct.wav", "48000", "2", "pcm_s24le"),
        ("lossless.flac", "44100", "1", "flac"),
        ("compressed.mp3", "44100", "2", "libmp3lame"),
        ("container.m4a", "48000", "1", "aac"),
        ("adts.aac", "44100", "2", "aac"),
        ("vorbis.ogg", "48000", "2", "libvorbis"),
        ("big-endian.aiff", "44100", "1", "pcm_s16be"),
    ] {
        let path = directory.path().join(name);
        tone(&path, rate, channels, codec);
        let info = audio::inspect(&path).await.unwrap();
        assert_eq!(info.sample_rate, rate);
        assert_eq!(info.channels.to_string(), channels);
        assert!(info.duration.unwrap().parse::<f64>().unwrap() >= 0.2);
    }
    let invalid = directory.path().join("invalid.wav");
    std::fs::write(&invalid, b"not audio").unwrap();
    assert!(audio::inspect(&invalid).await.is_err());
}

#[test]
fn catalog_rejects_mismatched_checkpoint() {
    let catalog = models::catalog().unwrap();
    let model = catalog.first().unwrap();
    let invalid = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(invalid.path(), b"not a checkpoint").unwrap();
    assert!(model.verify(invalid.path()).is_err());
    assert!(model.vocals_sdr.is_none());
    assert!(model.instrumental_sdr.is_none());
}

#[tokio::test]
async fn cancelled_job_leaves_no_output() {
    let catalog = models::catalog().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let settings = Settings {
        output: Some(directory.path().to_owned()),
        ..Settings::default()
    };
    let (sender, receiver) = tokio::sync::oneshot::channel();
    sender.send(()).unwrap();
    let error = separation::separate(
        Path::new("unused"),
        &catalog[0],
        &settings,
        receiver,
        |_| {},
    )
    .await
    .unwrap_err();
    assert_eq!(error.to_string(), "Cancelled");
    assert_eq!(directory.path().read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn persists_history_with_quoted_filenames() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("history.sqlite");
    assert!(history::load(&database).await.unwrap().is_empty());
    let record = Record {
        input: "Artist's song.wav".into(),
        model_id: "kim-vocal-2".into(),
        settings: Settings {
            format: Format::Flac,
            ..Settings::default()
        },
        outcome: Outcome::Completed(vec!["Vocals.flac".into(), "Instrumental.flac".into()]),
    };
    history::append(&database, &record).await.unwrap();
    let mut records = history::load(&database).await.unwrap();
    assert_eq!(records.len(), 1);
    let restored = records.pop().unwrap();
    assert_eq!(restored.input, record.input);
    assert_eq!(restored.settings.format, Format::Flac);
    assert!(matches!(restored.outcome, Outcome::Completed(stems) if stems.len() == 2));
}

#[tokio::test]
#[ignore = "requires an installed, verified Kim Vocal 2 checkpoint and Audio Separator"]
async fn real_worker_exports_readable_stems() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("tone.wav");
    tone(&input, "44100", "2", "pcm_s16le");
    let settings = Settings {
        output: Some(directory.path().to_owned()),
        ..Settings::default()
    };
    let catalog = models::catalog().unwrap();
    let (_sender, receiver) = tokio::sync::oneshot::channel();
    let stems = separation::separate(&input, &catalog[0], &settings, receiver, |_| {})
        .await
        .unwrap();
    assert_eq!(stems.len(), 2);
    for stem in stems {
        let info = audio::inspect(&stem).await.unwrap();
        assert_eq!(info.sample_rate, "44100");
        assert_eq!(info.channels, 2);
        let duration = info.duration.unwrap().parse::<f64>().unwrap();
        assert!((duration - 0.25).abs() <= 1.0 / 44100.0);
    }
}
