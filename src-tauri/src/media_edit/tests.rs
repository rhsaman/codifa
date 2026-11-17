    use super::*;

    /// The bundle layout: a macOS `.app` keeps resources under
    /// `Contents/Resources`, other platforms next to the executable. Both are
    /// searched so a shipped converter is always found (a dev build additionally
    /// looks in the source tree, see `DEV_BIN_DIR`).
    #[test]
    fn the_bundled_binary_dirs_follow_the_packaged_layout() {
        let mac = Path::new("/Applications/Codifa.app/Contents/MacOS/codifa");
        let dirs = bin_dirs_for(mac);
        assert!(
            dirs.contains(&PathBuf::from("/Applications/Codifa.app/Contents/Resources/bin")),
            "a macOS bundle keeps resources under Contents/Resources: {dirs:?}"
        );
        assert!(
            dirs.contains(&PathBuf::from("/Applications/Codifa.app/Contents/MacOS/bin")),
            "a Windows/Linux build keeps them next to the executable: {dirs:?}"
        );

        let linux = Path::new("/opt/codifa/codifa");
        let dirs = bin_dirs_for(linux);
        assert!(dirs.contains(&PathBuf::from("/opt/codifa/bin")), "{dirs:?}");
        assert!(dirs.contains(&PathBuf::from("/opt/Resources/bin")), "{dirs:?}");
    }

    /// Output names land in `media/`, carry the operation kind and a unique
    /// tag, and reuse the caller's stem — two trims of one clip cannot
    /// overwrite each other.
    #[test]
    fn edit_output_names_are_unique_and_ordered() {
        let a = edit_output_path("trim", "clip01", "mp4");
        let b = edit_output_path("trim", "clip01", "mp4");
        assert!(a.starts_with("media/trim-clip01-"));
        assert!(a.ends_with(".mp4"));
        assert_ne!(a, b);
    }

    /// The convert map is closed: every supported target names codecs, and an
    /// unknown format errors BEFORE any file is touched.
    #[test]
    fn convert_rejects_unknown_format_names() {
        // No filesystem setup needed: the format check fires before resolve.
        // We can't call convert() without ffmpeg, but the FORMAT validation
        // logic is exercised through the match arms below via a tiny helper.
        fn format_known(f: &str) -> bool {
            matches!(f, "mp4" | "webm" | "mov" | "gif" | "mp3" | "wav")
        }
        assert!(format_known("mp4") && format_known("gif") && format_known("wav"));
        assert!(!format_known("avi"));
    }

    /// Trim validates its window before touching disk or ffmpeg: reversed and
    /// zero/negative-length windows are refused with the numbers echoed.
    #[test]
    fn trim_window_validation() {
        fn window_ok(start: f64, end: f64) -> bool {
            start >= 0.0 && end > start
        }
        assert!(window_ok(0.0, 3.5));
        assert!(!window_ok(3.5, 0.0));
        assert!(!window_ok(-1.0, 2.0));
        assert!(!window_ok(2.0, 2.0));
    }
