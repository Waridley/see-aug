use freya::{engine::prelude::*, prelude::*};
use log::error;
use skia_safe::{vertices, Vertices as SkiaVertices};
use std::{
	cell::Cell,
	rc::Rc,
	sync::{
		atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
		Arc, Mutex,
	},
	time::{Duration, Instant},
};

#[derive(Debug, Copy, Clone, PartialEq)]
enum PathMsg {
	Start(CursorPoint, f64),
	Move(CursorPoint, f64),
	End(CursorPoint),
}

// TODO: Put these in a configuration struct.
static VARY_WIDTH: AtomicBool = AtomicBool::new(true);
static VARY_ALPHA: AtomicBool = AtomicBool::new(false);
static DRAW_INTERVAL_MILLIS: AtomicU64 = AtomicU64::new(1000 / 240);

fn normalized_force(force: Option<Force>) -> Option<f64> {
	match force {
		Some(Force::Calibrated {
			force,
			max_possible_force,
			..
		}) if max_possible_force > 0.0 => Some((force / max_possible_force).clamp(0.0, 1.0)),
		Some(Force::Normalized(force)) => Some(force.clamp(0.0, 1.0)),
		_ => None,
	}
}

fn pointer_force(event: &PointerEventData) -> f64 {
	match event {
		PointerEventData::Touch(touch) => normalized_force(touch.force).unwrap_or(0.5),
		PointerEventData::Mouse(_) => 1.0,
	}
}

fn bump(mut revision: State<u64>, last_update: &Rc<Cell<Instant>>, immediate: bool) {
	let now = Instant::now();
	if immediate
		|| now.duration_since(last_update.get())
			>= Duration::from_millis(DRAW_INTERVAL_MILLIS.load(Relaxed))
	{
		last_update.set(now);
		let next = *revision.peek() + 1;
		revision.set(next);
	}
}

#[derive(Debug, Copy, Clone)]
struct Sample {
	/// Position.
	pos: CursorPoint,
	/// Pen force.
	f: f32,
}

struct StrokePipeline {
	paint: Paint,
	rendered: Vec<SkiaVertices>,
	pending_quads: Vec<SkiaVertices>,
	in_progress_points: Vec<Point>,
	in_progress_colors: Vec<SkColor>,
	last_sample: Option<Sample>,
	came_from: Option<Sample>,
}

impl StrokePipeline {
	fn new() -> Self {
		let mut paint = Paint::default();
		paint.set_anti_alias(true);
		paint.set_color(SkColor::from_argb(255, 0, 0, 0));
		Self {
			paint,
			rendered: Vec::new(),
			pending_quads: Vec::new(),
			in_progress_points: Vec::new(),
			in_progress_colors: Vec::new(),
			last_sample: None,
			came_from: None,
		}
	}

	fn draw(&self, canvas: &Canvas) {
		for stroke in &self.rendered {
			canvas.draw_vertices(stroke, BlendMode::Modulate, &self.paint);
		}
		for stroke in &self.pending_quads {
			canvas.draw_vertices(stroke, BlendMode::Modulate, &self.paint);
		}
	}

	/// Merge all pending quads and already-merged progress into a new `SkiaVertices`
	/// object. Don't call too often, so that an ever-increasing buffer of
	/// vertices doesn't keep getting invalidated and re-pushed to the GPU.
	fn finalize_stroke(&mut self) {
		if self.in_progress_points.is_empty() {
			return;
		}
		let len = self.in_progress_points.len();
		let mut builder = vertices::Builder::new(
			vertices::VertexMode::TriangleStrip,
			len,
			0,
			vertices::BuilderFlags::HAS_COLORS,
		);
		builder
			.positions()
			.clone_from_slice(&self.in_progress_points);
		builder
			.colors()
			.expect("colors should exist since we passed `BuilderFlags::HAS_COLORS`")
			.clone_from_slice(&self.in_progress_colors);
		self.rendered.push(builder.detach());
		self.pending_quads.clear();
		self.in_progress_points.clear();
		self.in_progress_colors.clear();
	}

	fn message(&mut self, msg: PathMsg) {
		match msg {
			PathMsg::Start(pos, force) => {
				self.finalize_stroke();
				self.pending_quads.clear();
				self.came_from = None;
				self.last_sample = Some(Sample {
					pos,
					f: force as f32,
				});
			}
			PathMsg::Move(pos, force) => {
				let Some(last) = self.last_sample else {
					error!("trying to continue path that is not started");
					return;
				};
				let dir = pos - last.pos;
				let mut normal = Point::new(-dir.y as f32, dir.x as f32);
				normal.normalize();

				let prev_dir = if let Some(came_from) = self.came_from {
					last.pos - came_from.pos
				} else {
					dir
				};
				let mut prev_normal = Point::new(-prev_dir.y as f32, prev_dir.x as f32);
				prev_normal.normalize();

				let ([p1, p2], c1) = Self::verts_for(prev_normal, last);

				if self.in_progress_points.is_empty() {
					// Push the first 2 vertices
					self.push_verts(p1, p2, c1);
				}
				let sample = Sample {
					pos,
					f: force as f32,
				};
				let ([p3, p4], c2) = Self::verts_for(normal, sample);
				if dir.length() > 2.0 {
					// don't draw lines too short
					self.push_verts(p3, p4, c2);
				} else {
					return;
				}
				self.gen_quad([p1, p2, p3, p4], [c1, c1, c2, c2]);
				self.came_from = Some(last);
				self.last_sample = Some(sample);
			}
			PathMsg::End(pos) => {
				let Some(last) = self.last_sample.take() else {
					error!("trying to end a path that is not started");
					return;
				};
				if self.in_progress_points.is_empty() {
					error!("trying to end path with missing points");
					return;
				}
				let dir = pos - last.pos;
				let mut normal = Point::new(-dir.y as f32, dir.x as f32);
				normal.normalize();

				let ([p1, p2], color1) = Self::verts_for(normal, last);
				let ([p3, p4], color2) = Self::verts_for(normal, Sample { pos, f: 0.0 });
				self.push_verts(p3, p4, color2);
				self.gen_quad([p1, p2, p3, p4], [color1, color1, color2, color2]);
				self.finalize_stroke();
				self.came_from = None;
			}
		}
	}

	fn verts_for(normal: Point, Sample { pos, f }: Sample) -> ([Point; 2], SkColor) {
		let pos = Point::new(pos.x as f32, pos.y as f32);
		let width_percent = if VARY_WIDTH.load(Relaxed) { f } else { 1.0 };
		let alpha_percent = if VARY_ALPHA.load(Relaxed) { f } else { 1.0 };
		let offset = normal * width_percent * 6.0;
		let color = SkColor::from_argb((255.0 * alpha_percent) as u8, 0, 0, 0);
		([pos + offset, pos - offset], color)
	}

	fn push_verts(&mut self, p1: Point, p2: Point, color: SkColor) {
		self.in_progress_points.push(p1);
		self.in_progress_points.push(p2);
		self.in_progress_colors.push(color);
		self.in_progress_colors.push(color);
	}

	fn gen_quad(&mut self, points: [Point; 4], colors: [SkColor; 4]) {
		let mut builder = vertices::Builder::new(
			vertices::VertexMode::TriangleStrip,
			4,
			0,
			vertices::BuilderFlags::HAS_COLORS,
		);
		builder.positions().clone_from_slice(&points);
		builder
			.colors()
			.expect("colors should exist since we passed `BuilderFlags::HAS_COLORS`")
			.clone_from_slice(&colors);
		self.pending_quads.push(builder.detach());
	}
}

#[derive(PartialEq, Clone)]
pub struct AnnotationCanvas {
	pub children: ElementChildren,
	/// Whether the canvas should expand to fill its parent. Used for the
	/// standalone canvas in tests, but not for canvases wrapped around a page.
	pub fill: bool,
}

impl Component for AnnotationCanvas {
	fn render(&self) -> impl IntoElement {
		let pipeline = use_hook(|| Arc::new(Mutex::new(StrokePipeline::new())));
		let mut pen_down = use_state(|| false);
		let revision = use_state(|| 0u64);
		let _ = revision.read();
		let last_update = use_hook(|| Rc::new(Cell::new(Instant::now())));

		let callback = RenderCallback::new({
			let pipeline = pipeline.clone();
			move |context| {
				let RenderTarget::Background { canvas, .. } = &mut context.target else {
					return;
				};
				pipeline.lock().unwrap().draw(canvas);
			}
		});

		let start_path = {
			let pipeline = pipeline.clone();
			let last_update = last_update.clone();
			move |e: Event<PointerEventData>| {
				if !e.is_primary() {
					return;
				}
				let force = pointer_force(&e);
				pipeline
					.lock()
					.unwrap()
					.message(PathMsg::Start(e.element_location(), force));
				pen_down.set(true);
				bump(revision, &last_update, true);
			}
		};

		let continue_path = {
			let pipeline = pipeline.clone();
			let last_update = last_update.clone();
			move |e: Event<PointerEventData>| {
				if !*pen_down.peek() {
					return;
				}
				let force = pointer_force(&e);
				pipeline
					.lock()
					.unwrap()
					.message(PathMsg::Move(e.element_location(), force));
				bump(revision, &last_update, false);
			}
		};

		let end_path = {
			let pipeline = pipeline.clone();
			let last_update = last_update.clone();
			move |e: Event<PointerEventData>| {
				if !e.is_primary() || !*pen_down.peek() {
					return;
				}
				pipeline
					.lock()
					.unwrap()
					.message(PathMsg::End(e.element_location()));
				pen_down.set(false);
				bump(revision, &last_update, true);
			}
		};

		let on_leave = {
			let pipeline = pipeline.clone();
			let last_update = last_update.clone();
			move |e: Event<PointerEventData>| {
				if !*pen_down.peek() {
					return;
				}
				pipeline
					.lock()
					.unwrap()
					.message(PathMsg::End(e.element_location()));
				pen_down.set(false);
				bump(revision, &last_update, true);
			}
		};

		let mut container = (if self.fill {
			rect().expanded()
		} else {
			rect().width(freya::prelude::Size::fill())
		})
		.background(callback)
		.on_pointer_down(start_path)
		.on_pointer_move(continue_path)
		.on_global_pointer_up(end_path)
		.on_pointer_leave(on_leave);

		match self.children.clone() {
			ElementChildren::Owned(children) => {
				container = container.children(children);
			}
			ElementChildren::Retained(children) => {
				container = container.retained_children(children);
			}
		}

		container
	}
}
