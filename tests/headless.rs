use freya::prelude::CursorPoint;
use freya_testing::prelude::*;
use image::ImageReader;
use see_aug::annotation_test_app as app;

fn send_pen(
	test: &mut TestingRunner,
	name: TouchEventName,
	phase: TouchPhase,
	pos: impl Into<CursorPoint>,
	force: Option<Force>,
) {
	test.send_event(PlatformEvent::Touch {
		name,
		location: pos.into(),
		finger_id: 0,
		phase,
		force,
	});
	test.sync_and_update();
}

fn draw_pen_stroke(test: &mut TestingRunner, force: f64) {
	send_pen(
		test,
		TouchEventName::TouchStart,
		TouchPhase::Started,
		(100., 200.),
		Some(Force::Normalized(force)),
	);
	send_pen(
		test,
		TouchEventName::TouchMove,
		TouchPhase::Moved,
		(200., 200.),
		Some(Force::Normalized(force)),
	);
	send_pen(
		test,
		TouchEventName::TouchMove,
		TouchPhase::Moved,
		(300., 200.),
		Some(Force::Normalized(force)),
	);
	send_pen(
		test,
		TouchEventName::TouchEnd,
		TouchPhase::Ended,
		(300., 200.),
		Some(Force::Normalized(force)),
	);
}

fn dark_pixels(test: &mut TestingRunner) -> usize {
	let png = test.render();
	let image = ImageReader::new(std::io::Cursor::new(png.as_bytes()))
		.with_guessed_format()
		.expect("PNG should be readable")
		.decode()
		.expect("PNG should decode")
		.to_rgb8();

	image
		.pixels()
		.filter(|pixel| pixel[0] < 128 && pixel[1] < 128 && pixel[2] < 128)
		.count()
}

#[test]
fn empty_canvas_renders_without_strokes() {
	let mut test = launch_test(app);
	assert_eq!(dark_pixels(&mut test), 0);
}

#[test]
fn hover_does_not_create_a_stroke() {
	let mut test = launch_test(app);
	test.move_cursor_to((250., 250.));
	assert_eq!(dark_pixels(&mut test), 0);
}

#[test]
fn mouse_stroke_renders() {
	let mut test = launch_test(app);
	test.press_at((100., 200.));
	test.move_cursor_to((300., 200.));
	test.release_at((300., 200.));
	assert!(dark_pixels(&mut test) > 0);
}

#[test]
fn pen_pressure_changes_stroke_width() {
	let thin_pixels = {
		let mut test = launch_test(app);
		draw_pen_stroke(&mut test, 0.2);
		dark_pixels(&mut test)
	};

	let thick_pixels = {
		let mut test = launch_test(app);
		draw_pen_stroke(&mut test, 1.0);
		dark_pixels(&mut test)
	};

	assert!(thin_pixels > 0, "low-pressure stroke should still render");
	assert!(
		thick_pixels > thin_pixels * 2,
		"high-pressure stroke should be wider: thin={thin_pixels}, thick={thick_pixels}"
	);
}
