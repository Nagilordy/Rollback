//! Decisions about playback, in plain functions with tests. The player only carries them out.
//!
//! Dolby Vision 5 (Jellyfin: "DOVI") has no normal picture inside: shown as it is, it is pink and
//! green. The fix is the conversion step on this PC (FFmpeg's libplacebo filter). It is never fixed
//! by asking the server first: that depends on the server's version and settings.

use crate::model::{Item, Stream};

/// Settings that gave correct colours on real screens. Change only after checking on one.
pub const DV_CONVERT: &str =
    "lavfi=[libplacebo=apply_dolbyvision=1:tonemapping=bt.2446a:colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv:format=yuv420p]";
/// GPU decoding straight into the picture, then with a copy, before giving up on the GPU.
pub const HWDEC_DIRECT: &str = "vaapi,nvdec,d3d11va,vaapi-copy,nvdec-copy,auto-safe";
/// Decoding by the processor (dav1d for AV1).
pub const HWDEC_OFF: &str = "no";
/// GPU decoding that hands frames to the conversion step.
pub const HWDEC_COPY: &str = "vaapi-copy,nvdec-copy,d3d11va-copy,auto-copy-safe";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Quality {
    /// The original file; the server's version only when it can't play here.
    #[default]
    Automatic,
    Original,
    Server,
}

pub fn is_dolby_vision_only(streams: &[Stream]) -> bool {
    streams.iter().find(|s| s.kind == "Video").is_some_and(|s| s.range == "DOVI")
}

pub fn is_disc(item: &Item) -> bool {
    (!item.video_type.is_empty() && item.video_type != "VideoFile") || ["iso", "bluray", "dvd"].contains(&item.container.to_ascii_lowercase().as_str())
}

/// Start with the server's converted version instead of the original file?
/// `dv_works`: false once the conversion step has failed on this PC.
pub fn starts_with_server(item: &Item, quality: Quality, dv_works: bool) -> bool {
    if is_disc(item) {
        return true; // disc images can't be streamed as one file
    }
    match quality {
        Quality::Server => true,
        Quality::Original => false,
        Quality::Automatic => is_dolby_vision_only(&item.streams) && !dv_works,
    }
}

/// After the original failed to open: try the server's version, unless told never to.
pub fn falls_back_to_server(quality: Quality, was_server: bool) -> bool {
    !was_server && quality != Quality::Original
}

/// What mpv gets before a video opens: (decoder list, picture filter).
pub fn picture(streams: &[Stream], server: bool) -> (&'static str, &'static str) {
    let av1 = streams.iter().find(|s| s.kind == "Video").is_some_and(|s| s.codec.eq_ignore_ascii_case("av1"));
    match (server, is_dolby_vision_only(streams), av1) {
        (false, true, _) => (HWDEC_COPY, DV_CONVERT),
        // Some graphics cards give empty (green) AV1 pictures and say nothing, so nothing would fall back.
        (false, false, true) => (HWDEC_OFF, ""),
        _ => (HWDEC_DIRECT, ""),
    }
}

/// Whether a line of mpv's log says the conversion step failed. Only real errors count.
pub fn dv_step_failed(level: &str, prefix: &str, text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    matches!(level, "error" | "fatal")
        && (t.contains("disabling filter")
            || ((prefix.contains("libplacebo") || t.contains("libplacebo")) && (t.contains("fail") || t.contains("error") || t.contains("no such filter"))))
}

/// Which mpv track shows a Jellyfin stream: the n-th of its kind (mpv counts from 1). Tracks
/// inside the file come first, then external ones in the order they were added.
pub fn mpv_track(streams: &[Stream], index: i64) -> Option<usize> {
    let wanted = streams.iter().find(|s| s.index == index)?;
    let same = |ext: bool| streams.iter().filter(move |s| s.kind == wanted.kind && s.external == ext);
    let place = same(wanted.external).position(|s| s.index == index)?;
    Some(1 + place + if wanted.external { same(false).count() } else { 0 })
}

/// Where to start: a few seconds before the saved place, or the beginning when it's (nearly) done.
pub fn resume_at(position: f64, runtime: f64) -> f64 {
    if position < 10.0 || (runtime > 0.0 && position > runtime - 20.0) { 0.0 } else { position - 3.0 }
}

/// The video stopped at `position`: was the connection cut, and not the title over? mpv says the same
/// for both. `last_cut`: where that was assumed before. Ending there again is a real end (some files
/// say they are longer than they are).
pub fn cut_off(position: f64, length: f64, last_cut: Option<f64>) -> bool {
    let missing = length - position;
    length > 0.0 && missing > (length * 0.02).max(10.0) && last_cut.is_none_or(|at| (position - at).abs() > 10.0)
}

/// Whether the "Up next" card shows: from the credits on, or in the last half minute.
pub fn up_next_due(position: f64, duration: f64, credits: Option<f64>) -> bool {
    duration > 60.0 && position >= credits.unwrap_or(duration - 30.0).min(duration - 5.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(range: &str) -> Item {
        Item { streams: vec![Stream { kind: "Video".into(), range: range.into(), ..Default::default() }], ..Default::default() }
    }

    #[test]
    fn the_original_file_plays_by_default() {
        for r in ["SDR", "HDR10", "DOVI", "DOVIWithHDR10", ""] {
            assert!(!starts_with_server(&video(r), Quality::Automatic, true), "{r}");
        }
        assert!(starts_with_server(&video("SDR"), Quality::Server, true));
        assert!(starts_with_server(&Item { container: "iso".into(), ..video("SDR") }, Quality::Original, true));
    }

    #[test]
    fn dolby_vision_5_is_converted_on_this_pc() {
        let dv = video("DOVI");
        assert_eq!(picture(&dv.streams, false), (HWDEC_COPY, DV_CONVERT));
        assert_eq!(picture(&dv.streams, true), (HWDEC_DIRECT, ""));
        assert_eq!(picture(&video("DOVIWithHDR10").streams, false), (HWDEC_DIRECT, ""));
        // Only when that step doesn't work here is the server asked, and never against "Original".
        assert!(starts_with_server(&dv, Quality::Automatic, false));
        assert!(!starts_with_server(&dv, Quality::Original, false));
    }

    #[test]
    fn the_conversion_settings_stay_as_checked_on_a_real_screen() {
        assert_eq!(
            DV_CONVERT,
            "lavfi=[libplacebo=apply_dolbyvision=1:tonemapping=bt.2446a:colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv:format=yuv420p]"
        );
        assert!(HWDEC_COPY.split(',').all(|d| d.contains("copy")));
    }

    /// A real graphics card gave empty AV1 pictures without an error: all green on screen.
    #[test]
    fn av1_is_decoded_by_the_processor() {
        let coded = |range: &str, codec: &str| vec![Stream { kind: "Video".into(), range: range.into(), codec: codec.into(), ..Default::default() }];
        for range in ["SDR", "HDR10"] {
            assert_eq!(picture(&coded(range, "av1"), false), (HWDEC_OFF, ""));
            for other in ["h264", "hevc", "vp9"] {
                assert_eq!(picture(&coded(range, other), false), (HWDEC_DIRECT, ""), "{other} stays on the graphics card");
            }
        }
        assert_eq!(picture(&coded("SDR", "av1"), true), (HWDEC_DIRECT, ""), "the server's version isn't AV1");
        assert_eq!(picture(&coded("DOVI", "av1"), false), (HWDEC_COPY, DV_CONVERT), "Dolby Vision keeps its own settings");
    }

    #[test]
    fn only_errors_mean_the_conversion_failed() {
        assert!(dv_step_failed("error", "vf", "Disabling filter lavfi.00 because it has failed."));
        assert!(!dv_step_failed("info", "vo/gpu-next/libplacebo", "probe failed"));
        assert!(!dv_step_failed("error", "ffmpeg/demuxer", "connection failed"));
    }

    #[test]
    fn tracks_match_between_jellyfin_and_mpv() {
        let s = |index, kind: &str, external| Stream { index, kind: kind.into(), external, ..Default::default() };
        // Whatever way a server numbers external files (first or last), the match holds.
        let last = [s(0, "Video", false), s(1, "Audio", false), s(2, "Audio", false), s(3, "Subtitle", false), s(4, "Subtitle", true)];
        assert_eq!((mpv_track(&last, 2), mpv_track(&last, 3), mpv_track(&last, 4)), (Some(2), Some(1), Some(2)));
        let first = [s(0, "Subtitle", true), s(1, "Video", false), s(2, "Audio", false), s(3, "Subtitle", false)];
        assert_eq!((mpv_track(&first, 0), mpv_track(&first, 3), mpv_track(&first, 9)), (Some(2), Some(1), None));
    }

    #[test]
    fn falling_back_and_resuming() {
        assert!(falls_back_to_server(Quality::Automatic, false));
        assert!(!falls_back_to_server(Quality::Automatic, true));
        assert!(!falls_back_to_server(Quality::Original, false));
        assert_eq!((resume_at(5.0, 100.0), resume_at(50.0, 100.0), resume_at(95.0, 100.0)), (0.0, 47.0, 0.0));
    }

    #[test]
    fn a_lost_connection_is_not_the_end() {
        let (film, episode, song) = (7200.0, 1421.0, 200.0);
        assert!(cut_off(600.0, film, None) && cut_off(1000.0, episode, None) && cut_off(90.0, song, None));
        // Over: the last moments may be missing from what was seen last.
        assert!(!cut_off(film - 1.0, film, None) && !cut_off(episode, episode, None) && !cut_off(song - 2.0, song, None));
        assert!(!cut_off(50.0, 0.0, None), "a length nobody knows");
        // Opened again there, and it ends there again: the file is shorter than it says.
        assert!(!cut_off(1000.5, episode, Some(1000.0)));
        // It went on, and was cut another time; or somebody went back.
        assert!(cut_off(1200.0, episode, Some(1000.0)) && cut_off(300.0, episode, Some(1000.0)));
    }

    #[test]
    fn up_next() {
        assert!(!up_next_due(1000.0, 1500.0, None));
        assert!(up_next_due(1475.0, 1500.0, None));
        assert!(up_next_due(1400.0, 1500.0, Some(1390.0)));
        assert!(!up_next_due(29.0, 30.0, None));
    }
}
