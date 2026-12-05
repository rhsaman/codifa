    use super::*;

    #[test]
    fn schema_advertises_every_action() {
        let actions = schema()["function"]["parameters"]["properties"]["action"]["enum"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for expected in [
            "screenshot",
            "zoom",
            "list_screens",
            "click",
            "double_click",
            "right_click",
            "move",
            "drag",
            "type",
            "key",
            "scroll",
        ] {
            assert!(
                actions.iter().any(|a| a.as_str() == Some(expected)),
                "missing {expected}"
            );
        }
        // Drag, the screenshot targeting arguments and the mouse-button
        // arguments must be describable, or the model has no way to issue them.
        let props = &schema()["function"]["parameters"]["properties"];
        for expected in ["to_x", "to_y", "coordinate_space", "display", "window", "width", "height", "button", "clicks", "reason"] {
            assert!(
                props[expected].is_object(),
                "the schema must declare `{expected}`: a model cannot pass an argument it was never told about"
            );
        }
        assert_eq!(
            props["coordinate_space"]["enum"],
            json!(["image", "screen"])
        );
        assert_eq!(props["x"]["type"], "number");
        assert_eq!(props["y"]["type"], "number");
    }

    #[test]
    fn permission_reason_names_the_act_and_its_target() {
        // The permission card must answer "allow WHAT?", not repeat the tool
        // name. Each action states its own act and, when it has one, target.
        assert_eq!(
            permission_reason(
                &json!({"action": "screenshot", "reason": "The user asked me to read the crash dialog"})
            ),
            "The user asked me to read the crash dialog"
        );
        assert_eq!(
            permission_reason(&json!({"action": "screenshot", "window": "Chrome"})),
            "Take a screenshot of the `Chrome` window."
        );
        assert_eq!(
            permission_reason(&json!({"action": "click", "x": 10, "y": 20})),
            "Click the desktop at (10, 20)."
        );
        assert_eq!(
            permission_reason(&json!({"action": "click", "x": 10, "y": 20, "button": "right"})),
            "Right-click the desktop at (10, 20)."
        );
        assert_eq!(
            permission_reason(&json!({"action": "type", "text": "hello"})),
            "Type \"hello\" into an app."
        );
        assert_eq!(
            permission_reason(&json!({"action": "key", "key": "return"})),
            "Press the `return` key on the desktop."
        );
        assert_eq!(
            permission_reason(
                &json!({"action": "drag", "x": 1, "y": 2, "to_x": 3, "to_y": 4})
            ),
            "Drag the mouse from (1, 2) to (3, 4)."
        );
        assert_eq!(
            permission_reason(&json!({"action": "screenshot"})),
            "Take a screenshot of the desktop."
        );
    }

    #[test]
    fn key_codes_cover_the_documented_names() {
        assert_eq!(key_code("return"), Some(36));
        assert_eq!(key_code("Escape"), Some(53));
        assert_eq!(key_code("nope"), None);
    }

    #[test]
    fn unknown_action_is_rejected_without_touching_the_desktop() {
        let err = run(&json!({"action": "explode"})).unwrap_err();
        assert!(err.contains("unknown computer action"), "{err}");
    }

    #[test]
    fn missing_coordinates_are_reported() {
        let err = run(&json!({"action": "click"})).unwrap_err();
        assert!(err.contains("`x` and `y` are required"), "{err}");
    }

    #[test]
    fn unknown_button_is_rejected() {
        let err = run(&json!({"action": "click", "x": 1, "y": 1, "button": "middle"})).unwrap_err();
        assert!(err.contains("\"left\" or \"right\""), "{err}");
    }

    /// A zoomed crop must map back into ITS OWN rectangle, not the display: the
    /// traced desktop agent aimed at a 16-point chevron in a downscaled
    /// full-display image, guessed (992, 1358) off the neighbouring stat blocks,
    /// and hit nothing. A crop keeps the pixels, so the note has to say where the
    /// rectangle starts and how wide the delivered image is.
    #[test]
    fn a_zoom_note_maps_the_crop_not_the_display() {
        // 400x300 points cropped out at (2100, 1200), delivered 1:1.
        let img = image::DynamicImage::from(image::RgbaImage::new(400, 300));
        let shot = save_shot(&img, "Zoomed".into(), 2100.0, 1200.0, 400.0).unwrap();
        assert!((shot.points_per_pixel - 1.0).abs() < 1e-9, "{}", shot.points_per_pixel);
        assert_eq!((shot.origin_x, shot.origin_y), (2100.0, 1200.0));

        // The same crop delivered at half width still maps to its 400 points, so
        // a coordinate read off the small image converts to the right place.
        let half = image::DynamicImage::from(image::RgbaImage::new(200, 150));
        let shot = save_shot(&half, "Zoomed".into(), 2100.0, 1200.0, 400.0).unwrap();
        assert!((shot.points_per_pixel - 2.0).abs() < 1e-9, "{}", shot.points_per_pixel);
    }

    #[test]
    fn image_coordinates_map_through_the_delivered_screenshot_scale() {
        let shot = Shot {
            path: String::new(),
            label: "screen".into(),
            width: 2560,
            height: 1440,
            points_per_pixel: 1.0,
            origin_x: 0.0,
            origin_y: 0.0,
        };
        let args = json!({"action":"click", "x":1400, "y":407});
        let mapped = image_coordinates_to_screen(&args, &shot, 2048).unwrap();
        assert_eq!(mapped["x"], 1750.0);
        assert_eq!(mapped["y"], 508.75);
        assert_eq!(mapped["coordinate_space"], "screen");
    }

    #[test]
    fn image_coordinates_preserve_zoom_origin_and_drag_endpoints() {
        let shot = Shot {
            path: String::new(),
            label: "zoom".into(),
            width: 320,
            height: 100,
            points_per_pixel: 0.5,
            origin_x: 1360.0,
            origin_y: 385.0,
        };
        let args = json!({"action":"drag", "x":10, "y":20, "to_x":30, "to_y":40});
        let mapped = image_coordinates_to_screen(&args, &shot, 2048).unwrap();
        assert_eq!(mapped["x"], 1365.0);
        assert_eq!(mapped["y"], 395.0);
        assert_eq!(mapped["to_x"], 1375.0);
        assert_eq!(mapped["to_y"], 405.0);
    }

    #[test]
    fn zoom_rectangle_from_image_coordinates_maps_back_to_screen_points() {
        let shot = Shot {
            path: String::new(),
            label: "zoom".into(),
            width: 320,
            height: 100,
            points_per_pixel: 0.5,
            origin_x: 1360.0,
            origin_y: 385.0,
        };
        let args = json!({"action":"zoom", "x":20, "y":10, "width":100, "height":20});
        let mapped = image_coordinates_to_screen(&args, &shot, 2048).unwrap();
        assert_eq!(mapped["x"], 1370.0);
        assert_eq!(mapped["y"], 390.0);
        assert_eq!(mapped["width"], 50.0);
        assert_eq!(mapped["height"], 10.0);
    }

    #[test]
    fn image_coordinates_outside_the_delivered_image_are_rejected() {
        let shot = Shot {
            path: String::new(),
            label: "screen".into(),
            width: 2560,
            height: 1440,
            points_per_pixel: 1.0,
            origin_x: 0.0,
            origin_y: 0.0,
        };
        let err = image_coordinates_to_screen(
            &json!({"action":"click", "x":2048, "y":10}),
            &shot,
            2048,
        )
        .unwrap_err();
        assert!(err.contains("outside"), "{err}");
    }

    #[test]
    fn a_zoom_without_its_rectangle_is_refused() {
        // A zoom with only x/y is ambiguous about WHAT to magnify; refuse it
        // rather than capture the whole display and call it a zoom.
        let err = run(&json!({"action": "zoom", "x": 10, "y": 10})).unwrap_err();
        assert!(err.contains("width"), "{err}");

        let err = run(&json!({"action": "zoom", "x": 10, "y": 10, "width": 40})).unwrap_err();
        assert!(err.contains("height"), "{err}");

        let err =
            run(&json!({"action": "zoom", "x": 10, "y": 10, "width": 0, "height": 0}))
                .unwrap_err();
        assert!(err.contains("at least 1 point"), "{err}");
    }

    #[test]
    fn shot_names_are_unique() {
        // Two captures in the same millisecond must not share a path: the image
        // cache and the history re-read both key off the file.
        let a = shot_path().unwrap();
        let b = shot_path().unwrap();
        assert_ne!(a, b);
        assert!(a.to_string_lossy().contains("codifa-computer"));
    }

    #[test]
    fn prepare_never_upscales_and_respects_the_edge_cap() {
        let display = Display {
            x: 0,
            y: 0,
            width: 1600,
            height: 1000,
            scale: 2.0,
            primary: true,
        };
        // A 2x capture of a 1600x1000 display becomes 1600x1000 (1px per point).
        let big = image::DynamicImage::from(image::RgbaImage::new(3200, 2000));
        let got = prepare(big, &display);
        assert_eq!((got.width(), got.height()), (1600, 1000));

        // A 1x display holding an already-small image is left alone.
        let small_display = Display { scale: 1.0, width: 800, height: 600, ..display };
        let small = image::DynamicImage::from(image::RgbaImage::new(800, 600));
        let got = prepare(small, &small_display);
        assert_eq!((got.width(), got.height()), (800, 600));

        // Anything longer than the cap is cut to it.
        let huge = image::DynamicImage::from(image::RgbaImage::new(6000, 3000));
        let got = prepare(huge, &small_display);
        assert_eq!(got.width(), MAX_IMAGE_EDGE);
        assert_eq!(got.height(), MAX_IMAGE_EDGE / 2);
    }

    /// A window capture is already downscaled to POINTS, so its mapping must use
    /// the window's own width — not the display's. Deriving it from the display
    /// made a 1280-point window on a 2560-point Retina screen map at 2.0 points
    /// per pixel; every `click` built from that image landed at twice the
    /// intended coordinate (traced: a blind click at 1700,60 for a window that
    /// only spans 1280 points).
    #[test]
    fn shot_mapping_uses_the_capture_box_not_the_display() {
        let img = image::DynamicImage::from(image::RgbaImage::new(1280, 800));
        let shot = save_shot(&img, "window".into(), 1280.0, 30.0, 1280.0).unwrap();
        assert!((shot.points_per_pixel - 1.0).abs() < 1e-9, "{}", shot.points_per_pixel);
        assert_eq!((shot.origin_x, shot.origin_y), (1280.0, 30.0));

        // A downscaled capture (2560 points shown in 1280 pixels) maps 2 points
        // per pixel, so the model's coordinates are still in screen points.
        let shot = save_shot(&img, "display".into(), 0.0, 0.0, 2560.0).unwrap();
        assert!((shot.points_per_pixel - 2.0).abs() < 1e-9, "{}", shot.points_per_pixel);

        // A missing span can never produce a zero/NaN multiplier.
        let shot = save_shot(&img, "unknown".into(), 0.0, 0.0, 0.0).unwrap();
        assert!((shot.points_per_pixel - 1.0).abs() < 1e-9);
    }
