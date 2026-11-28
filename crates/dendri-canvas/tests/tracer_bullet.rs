//! Tracer bullet: button COM to LED anode, checked against a hand oracle.
//! Expected coordinates are the certified pin positions plus the identity pose,
//! not the router's return value.

use dendri_canvas::{
    Camera, CanvasError, GridLevel, Ink, LogicLevel, PaintOp, Scene, grid_level, load_component,
    paint_ops, rasterize, wires_are_orthogonal,
};
use dendri_theme::PinClass;
use std::collections::BTreeMap;
use std::path::PathBuf;

fn component(id: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/components")
        .join(id)
}

fn oracle_scene() -> Result<Scene, CanvasError> {
    let button = load_component(&component("cmd-pushbutton-no-start"))?;
    let led = load_component(&component("led"))?;
    // Certified `<g id="df-pins">` coordinates, read from the asset SVGs.
    let com = button
        .pins
        .iter()
        .find(|pin| pin.port_id == "COM")
        .ok_or_else(|| CanvasError::Missing("COM".to_owned()))?;
    let anode = led
        .pins
        .iter()
        .find(|pin| pin.port_id == "A")
        .ok_or_else(|| CanvasError::Missing("A".to_owned()))?;
    assert_eq!((com.local_x, com.local_y), (96, 48));
    assert_eq!((anode.local_x, anode.local_y), (24, 144));
    assert_eq!(com.class, PinClass::Passive);
    assert_eq!(button.width, 96);
    assert_eq!(led.width, 96);
    assert_eq!(led.height, 144);
    assert!(
        button
            .artwork
            .as_ref()
            .is_some_and(|art| art.rgba.iter().any(|byte| *byte != 0))
    );
    assert!(
        led.artwork
            .as_ref()
            .is_some_and(|art| art.rgba.iter().any(|byte| *byte != 0))
    );

    let mut scene = Scene::new();
    let button_id = scene.place(&button, 0, 0);
    let led_id = scene.place(&led, 192, 0);
    scene.connect(&button_id, "COM", &led_id, "A")?;
    let mut levels = BTreeMap::new();
    let mut pins = BTreeMap::new();
    pins.insert("13".to_owned(), true);
    levels.insert("uno".to_owned(), pins);
    scene.bind_signal("wire-1", "uno", "13")?;
    scene.apply_digital(&levels);
    Ok(scene)
}

#[test]
fn button_to_led_matches_the_hand_oracle_and_raster() -> Result<(), CanvasError> {
    let scene = oracle_scene()?;
    // Identity pose: world = origin + local. Midpoint channel for the single wire
    // is (96 + 216) / 2 = 156. The path is horizontal, vertical, horizontal.
    let com = scene
        .pin_world("part-1", "COM")
        .ok_or_else(|| CanvasError::Missing("com".to_owned()))?;
    let anode = scene
        .pin_world("part-2", "A")
        .ok_or_else(|| CanvasError::Missing("anode".to_owned()))?;
    assert_eq!(com, (96, 48));
    assert_eq!(anode, (216, 144));

    let camera = Camera::default();
    let ops = paint_ops(&scene, &camera, 320, 200);
    assert!(wires_are_orthogonal(&ops));
    let wire = ops.iter().find_map(|op| match op {
        PaintOp::Wire {
            points,
            class,
            level,
        } => Some((points, class, level)),
        PaintOp::Backdrop
        | PaintOp::Grid { .. }
        | PaintOp::Body { .. }
        | PaintOp::Jump { .. }
        | PaintOp::Junction { .. }
        | PaintOp::PinMark { .. } => None,
    });
    let (points, class, level) = wire.ok_or_else(|| CanvasError::Missing("wire".to_owned()))?;
    assert_eq!(
        points.as_slice(),
        &[(96, 48), (156, 48), (156, 144), (216, 144)]
    );
    assert_eq!(*class, PinClass::Passive);
    assert_eq!(*level, LogicLevel::High);
    assert!(
        ops.iter().all(
            |op| !matches!(op, dendri_canvas::PaintOp::Wire { points, .. } if points.len() > 8)
        )
    );

    let image = rasterize(&ops, &camera, 320, 200)?;
    let passive = Ink::Pin(PinClass::Passive).color();
    assert_eq!(image.pixel(120, 48), Some(passive));
    assert_eq!(image.pixel(300, 8), Some(Ink::Backdrop.color()));
    assert_eq!(image.pixel(48, 180), Some(Ink::ModuleGrid.color()));

    let outline = scene.outline();
    let names: Vec<_> = outline.iter().map(|entry| entry.name.as_str()).collect();
    assert!(names.contains(&"Selection none"));
    assert!(names.contains(&"Terminal part-1 COM df-pin-passive"));
    assert!(names.contains(&"Terminal part-2 A df-pin-passive"));
    assert!(names.contains(&"Wire wire-1 high"));
    assert!(names.contains(&"Part part-2 led lit"));
    assert!(
        names
            .iter()
            .any(|name| name.contains("Part part-1 cmd-pushbutton-no-start"))
    );
    Ok(())
}

#[test]
fn low_zoom_draws_no_grid_and_high_zoom_draws_the_subgrid() -> Result<(), CanvasError> {
    assert_eq!(grid_level(0.25), GridLevel::None);
    let scene = Scene::new();
    let low = Camera {
        zoom: 0.25,
        ..Camera::default()
    };
    let ops = paint_ops(&scene, &low, 320, 200);
    assert!(ops.iter().all(|op| !matches!(op, PaintOp::Grid { .. })));
    let image = rasterize(&ops, &low, 320, 200)?;
    assert_eq!(image.pixel(12, 180), Some(Ink::Backdrop.color()));

    let high = Camera {
        zoom: 2.0,
        ..Camera::default()
    };
    let ops = paint_ops(&scene, &high, 320, 200);
    assert!(
        ops.iter()
            .any(|op| matches!(op, PaintOp::Grid { fine: true, .. }))
    );
    Ok(())
}

#[test]
fn a_low_wire_keeps_the_pin_color_and_opens_a_dash_gap() -> Result<(), CanvasError> {
    let mut scene = oracle_scene()?;
    let mut levels = BTreeMap::new();
    let mut pins = BTreeMap::new();
    pins.insert("13".to_owned(), false);
    levels.insert("uno".to_owned(), pins);
    scene.apply_digital(&levels);
    let camera = Camera::default();
    let ops = paint_ops(&scene, &camera, 320, 200);
    let image = rasterize(&ops, &camera, 320, 200)?;
    let passive = Ink::Pin(PinClass::Passive).color();
    // Dash period is 4 px: x=120 is drawn, x=124 is a gap. Color does not change.
    assert_eq!(image.pixel(120, 48), Some(passive));
    assert_ne!(image.pixel(124, 48), Some(passive));
    assert!(
        scene
            .outline()
            .iter()
            .any(|entry| entry.name == "Wire wire-1 low")
    );
    Ok(())
}

#[test]
fn outline_selection_moves_by_keyboard_offset() -> Result<(), CanvasError> {
    let mut scene = oracle_scene()?;
    scene.select_offset(1);
    assert_eq!(scene.selection_label(), "terminal part-1 COM");
    scene.select_offset(1);
    assert_eq!(scene.selection_label(), "terminal part-1 NO");
    let hit = scene.hit_test(96, 48);
    assert!(matches!(hit, dendri_canvas::Hit::Terminal { port, .. } if port == "COM"));
    Ok(())
}
