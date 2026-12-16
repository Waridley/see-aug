mod annotations;
mod page_rendering;
mod settings;

use freya::prelude::*;
use log::error;
use mr_imp::MRSFile;
use page_rendering::OpenPiece;
use settings::Settings;
use std::sync::Arc;
use tracing_subscriber::{filter, fmt, prelude::*, reload, Registry};

type ReloadHandle =
	reload::Handle<filter::Filtered<fmt::Layer<Registry>, filter::LevelFilter, Registry>, Registry>;

#[derive(Clone)]
pub struct AppState {
	pub log_reload_handle: ReloadHandle,
}

pub fn run() {
	let filtered_layer = fmt::layer().with_filter(filter::LevelFilter::DEBUG);
	let (filtered_layer, log_reload_handle) = reload::Layer::new(filtered_layer);
	let _ = tracing_subscriber::registry()
		.with(filtered_layer)
		.try_init();

	let runtime = tokio::runtime::Builder::new_multi_thread()
		.enable_all()
		.build()
		.expect("failed to build Tokio runtime");
	let _guard = runtime.enter();

	let state = AppState { log_reload_handle };

	launch(
		LaunchConfig::new().with_window(
			WindowConfig::new(app)
				.with_title("See Augmented")
				.with_size(1280., 720.)
				.with_root_context(state)
				.with_window_attributes(|attributes, _| attributes.with_maximized(true)),
		),
	);
}

/// A minimal canvas-only app used by the headless annotation tests.
pub fn annotation_test_app() -> impl IntoElement {
	annotations::AnnotationCanvas {
		children: ElementChildren::default(),
		fill: true,
	}
	.into_element()
}

pub fn app() -> impl IntoElement {
	let state = consume_root_context::<AppState>();
	let mut settings = use_state(Settings::default);

	use_side_effect({
		let state = state.clone();
		move || {
			let level = settings.read().log_level;
			if let Err(error) = state
				.log_reload_handle
				.modify(|layer| *layer.filter_mut() = level)
			{
				eprintln!("Failed to update log level: {error}");
			}
		}
	});

	let open_piece = use_state(|| None::<Arc<MRSFile>>);
	use_hook({
		let mut open_piece = open_piece;
		move || {
			spawn(async move {
				match MRSFile::load("crates/mr-imp/Menuet.mrs").await {
					Ok(file) => open_piece.set(Some(Arc::new(file))),
					Err(error) => error!("failed to open file: {error}"),
				}
			});
		}
	});
	let _ = open_piece.read();

	let on_key = move |e: Event<KeyboardEventData>| {
		// TODO: Change this to `Code::Backquote` when event bubbling works.
		// Or better yet, make a settings window.
		if e.code == Code::Escape {
			let level = match settings.peek().log_level {
				filter::LevelFilter::WARN => filter::LevelFilter::DEBUG,
				filter::LevelFilter::DEBUG => filter::LevelFilter::TRACE,
				_ => filter::LevelFilter::WARN,
			};
			settings.set(Settings { log_level: level });
		}
	};

	let mut root = rect().expanded().on_global_key_down(on_key);

	if let Some(piece) = open_piece.peek().as_ref() {
		root = root.child(page_rendering::piece_view(OpenPiece(piece.clone())));
	} else {
		root = root.child(rect().expanded().center().child("Loading..."));
	}

	root
}
