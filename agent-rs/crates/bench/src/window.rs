//! The window over the whole monitor, and the graphics card.

use std::{ffi::CString, mem, num::NonZeroU32, time::{Duration, Instant}};

use glow::HasContext;
use glutin::{
    config::{Config, ConfigTemplateBuilder, GlConfig},
    context::{ContextApi, ContextAttributesBuilder, NotCurrentGlContext, PossiblyCurrentContext},
    display::{GetGlDisplay, GlDisplay},
    surface::{GlSurface, Surface, SwapInterval, WindowSurface},
};
use glutin_winit::{DisplayBuilder, GlWindow};
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{KeyEvent, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{Key, NamedKey},
    monitor::MonitorHandle,
    raw_window_handle::HasWindowHandle,
    window::{Fullscreen, Window, WindowId, WindowLevel},
};

use crate::{BenchError, Options, Place, TITLE, clock::Clock, frame::{Frames, Task}, paint::{Paint, Sheet, Vertex}};

type Result<T, E = BenchError> = std::result::Result<T, E>;

/// A streamer's own monitor comes with its client.
const COMES_ON: Duration = Duration::from_secs(5);

const VERTEX: &str = "
uniform vec2 size;
in vec2 at;
in vec2 from;
in vec4 color;
out vec2 place;
out vec4 tint;
void main() {
    gl_Position = vec4(at.x / size.x * 2.0 - 1.0, 1.0 - at.y / size.y * 2.0, 0.0, 1.0);
    place = from;
    tint = color;
}";
const FRAGMENT: &str = "
uniform sampler2D sheet;
in vec2 place;
in vec4 tint;
out vec4 color;
void main() { color = texture(sheet, place) * tint; }";

fn window_error(error: impl std::fmt::Display) -> BenchError {
    BenchError::Window(error.to_string())
}

fn graphics_error(error: impl std::fmt::Display) -> BenchError {
    BenchError::Graphics(error.to_string())
}

pub fn show(options: Options, clock: Clock) -> Result<()> {
    let events = EventLoop::new().map_err(window_error)?;
    let period = Duration::from_secs(1) / options.fps;
    let frames = Frames::new(Task { fps: options.fps, plate: options.plate });
    let mut screen = Screen { place: options.place, output: options.output, since: Instant::now(), told: false, clock, frames, paint: Paint::default(), period, next: Instant::now(), shown: None, failed: None };
    events.run_app(&mut screen).map_err(window_error)?;
    screen.failed.map_or(Ok(()), Err)
}

struct Screen {
    place: Option<Place>,
    output: Option<String>,
    since: Instant,
    /// Whoever started it knows that it is there.
    told: bool,
    clock: Clock,
    frames: Frames,
    paint: Paint,
    period: Duration,
    next: Instant,
    shown: Option<Shown>,
    failed: Option<BenchError>,
}

impl ApplicationHandler for Screen {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        self.open(events);
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed | WindowEvent::KeyboardInput { event: KeyEvent { logical_key: Key::Named(NamedKey::Escape), .. }, .. } => events.exit(),
            WindowEvent::Resized(size) => {
                if let Some(shown) = &self.shown {
                    shown.window.resize_surface(&shown.surface, &shown.context);
                    tracing::debug!(target: "bench", ?size, "the window has another size");
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        self.open(events);
        let now = Instant::now();
        if let Some(shown) = self.shown.as_mut().filter(|_| now >= self.next) {
            let size = shown.window.inner_size();
            self.frames.draw(&mut self.paint, size.into(), self.clock.now());
            if let Err(error) = shown.draw(&self.paint, size) {
                self.fail(events, error);
                return;
            }
            if !self.told {
                self.told = true;
                println!("{}", shown.place());
            }
            self.next += self.period;
            // Far behind there is nothing to catch up with.
            if self.next + 4 * self.period < now {
                self.next = now;
            }
        }
        events.set_control_flow(ControlFlow::WaitUntil(self.next));
    }
}

impl Screen {
    /// Where it was asked for, as soon as there is such a monitor.
    fn open(&mut self, events: &ActiveEventLoop) {
        if self.shown.is_some() || self.failed.is_some() {
            return;
        }
        let monitor = match &self.output {
            Some(output) => match events.available_monitors().find(|m| m.name().is_some_and(|name| name.starts_with(output.as_str()))) {
                None if self.since.elapsed() < COMES_ON => {
                    self.next = Instant::now() + Duration::from_millis(200);
                    return;
                }
                None => return self.fail(events, BenchError::Window(format!("there is no monitor {output:?}"))),
                found => found,
            },
            None => monitor_at(events, self.place),
        };
        match Shown::open(events, self.place, monitor, true) {
            Ok(shown) => self.shown = Some(shown),
            Err(error) => self.fail(events, error),
        }
        self.next = Instant::now();
    }

    fn fail(&mut self, events: &ActiveEventLoop, error: BenchError) {
        self.failed = Some(error);
        events.exit();
    }
}

struct Shown {
    // In the order they have to go.
    card: Card,
    surface: Surface<WindowSurface>,
    context: PossiblyCurrentContext,
    window: Window,
}

/// The monitor there, or the nearest to it.
fn monitor_at(events: &ActiveEventLoop, place: Option<Place>) -> Option<MonitorHandle> {
    let Some(place) = place else { return events.primary_monitor() };
    let away = |monitor: &MonitorHandle| {
        let PhysicalPosition { x, y } = monitor.position();
        // Some systems tell places in real pixels and some do not.
        let logical = monitor.position().to_logical::<i32>(monitor.scale_factor());
        [(x, y), (logical.x, logical.y)].map(|(x, y)| x.abs_diff(place.x).saturating_add(y.abs_diff(place.y))).into_iter().min()
    };
    events.available_monitors().min_by_key(away)
}

impl Shown {
    fn open(events: &ActiveEventLoop, place: Option<Place>, monitor: Option<MonitorHandle>, visible: bool) -> Result<Self> {
        let mut attributes = Window::default_attributes().with_title(TITLE).with_decorations(false).with_resizable(false).with_window_level(WindowLevel::AlwaysOnTop).with_visible(visible);
        attributes = if cfg!(windows) {
            // Just as large as the monitor. As a full screen window it would
            // go straight to the screen, past what some streamers capture.
            let there = place.or_else(|| {
                let monitor = monitor.as_ref()?;
                Some(Place { x: monitor.position().x, y: monitor.position().y, width: monitor.size().width, height: monitor.size().height })
            });
            match there {
                Some(place) => attributes.with_position(PhysicalPosition::new(place.x, place.y)).with_inner_size(PhysicalSize::new(place.width, place.height)),
                None => attributes.with_maximized(true),
            }
        } else if !visible {
            attributes
        } else {
            attributes.with_fullscreen(Some(Fullscreen::Borderless(monitor)))
        };
        let plain = |configs: Box<dyn Iterator<Item = Config> + '_>| configs.min_by_key(Config::num_samples);
        // Without any the choice panics, and an error is worth more.
        let mut found = true;
        let (window, config) = DisplayBuilder::new()
            .with_window_attributes(Some(attributes))
            .build(events, ConfigTemplateBuilder::new(), |configs| {
                let config = plain(configs);
                found = config.is_some();
                config.expect("a graphics driver has a way to draw")
            })
            .map_err(graphics_error)?;
        let window = window.filter(|_| found).ok_or_else(|| BenchError::Window("there is none".into()))?;
        window.set_cursor_visible(false);

        let display = config.display();
        let handle = window.window_handle().map_err(window_error)?.as_raw();
        let modern = ContextAttributesBuilder::new().build(Some(handle));
        let embedded = ContextAttributesBuilder::new().with_context_api(ContextApi::Gles(None)).build(Some(handle));
        // SAFETY: the window outlives the context and the surface, see `Shown`.
        let context = unsafe { display.create_context(&config, &modern).or_else(|_| display.create_context(&config, &embedded)) }.map_err(graphics_error)?;
        let attributes = window.build_surface_attributes(Default::default()).map_err(window_error)?;
        // SAFETY: as above.
        let surface = unsafe { display.create_window_surface(&config, &attributes) }.map_err(graphics_error)?;
        let context = context.make_current(&surface).map_err(graphics_error)?;
        // Frames come when they are due, not when the monitor wants one.
        if let Err(error) = surface.set_swap_interval(&context, SwapInterval::DontWait) {
            tracing::warn!(target: "bench", %error, "the monitor sets the pace");
        }
        // SAFETY: the names come from this very context, which is current.
        let gl = unsafe { glow::Context::from_loader_function(|name| CString::new(name).map_or(std::ptr::null(), |name| display.get_proc_address(&name))) };
        Ok(Self { card: Card::new(gl)?, surface, context, window })
    }

    /// Where it really is. Some desktops tell only the monitor.
    fn place(&self) -> Place {
        let size = self.window.inner_size();
        let at = self.window.outer_position().ok().or_else(|| Some(self.window.current_monitor()?.position())).unwrap_or_default();
        Place { x: at.x, y: at.y, width: size.width, height: size.height }
    }

    fn draw(&mut self, paint: &Paint, size: PhysicalSize<u32>) -> Result<()> {
        if NonZeroU32::new(size.width).and(NonZeroU32::new(size.height)).is_none() {
            return Ok(());
        }
        self.card.draw(paint, size.width as i32, size.height as i32);
        self.surface.swap_buffers(&self.context).map_err(graphics_error)
    }
}

/// Everything here needs the context to be current, which it always is: there
/// is only this one.
struct Card {
    gl: glow::Context,
    size: Option<glow::UniformLocation>,
    pictures: Vec<(Sheet, glow::Texture)>,
}

impl Card {
    fn new(gl: glow::Context) -> Result<Self> {
        let head = if gl.version().is_embedded { "#version 300 es\nprecision highp float;" } else { "#version 150" };
        // SAFETY: the calls get what the specification asks for.
        unsafe {
            let program = gl.create_program().map_err(graphics_error)?;
            for (kind, text) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
                let shader = gl.create_shader(kind).map_err(graphics_error)?;
                gl.shader_source(shader, &format!("{head}\n{text}"));
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    return Err(graphics_error(gl.get_shader_info_log(shader)));
                }
                gl.attach_shader(program, shader);
            }
            for (n, name) in ["at", "from", "color"].into_iter().enumerate() {
                gl.bind_attrib_location(program, n as u32, name);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(graphics_error(gl.get_program_info_log(program)));
            }
            gl.use_program(Some(program));

            let array = gl.create_vertex_array().map_err(graphics_error)?;
            gl.bind_vertex_array(Some(array));
            let buffer = gl.create_buffer().map_err(graphics_error)?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
            let step = size_of::<Vertex>() as i32;
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, step, mem::offset_of!(Vertex, at) as i32);
            gl.vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, step, mem::offset_of!(Vertex, from) as i32);
            gl.vertex_attrib_pointer_f32(2, 4, glow::UNSIGNED_BYTE, true, step, mem::offset_of!(Vertex, color) as i32);
            for n in 0..3 {
                gl.enable_vertex_attrib_array(n);
            }
            gl.enable(glow::BLEND);
            gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);

            let mut pictures = vec![(Sheet::Plain, picture(&gl, 1, 1, &[255; 4])?)];
            for (sheet, file) in Sheet::PICTURES {
                let (width, height, dots) = decode(file)?;
                pictures.push((sheet, picture(&gl, width, height, &dots)?));
            }
            let size = gl.get_uniform_location(program, "size");
            Ok(Self { gl, size, pictures })
        }
    }

    fn draw(&self, paint: &Paint, width: i32, height: i32) {
        let gl = &self.gl;
        // SAFETY: vertices are plain numbers without gaps between them, and
        // the batches count exactly those there are.
        unsafe {
            gl.viewport(0, 0, width, height);
            gl.uniform_2_f32(self.size.as_ref(), width as f32, height as f32);
            let bytes = std::slice::from_raw_parts(paint.vertices.as_ptr().cast::<u8>(), size_of_val(paint.vertices.as_slice()));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STREAM_DRAW);
            let mut first = 0;
            for batch in &paint.batches {
                let picture = self.pictures.iter().find(|(sheet, _)| *sheet == batch.sheet).map(|(_, picture)| *picture);
                gl.bind_texture(glow::TEXTURE_2D, picture);
                gl.draw_arrays(if batch.lines { glow::LINES } else { glow::TRIANGLES }, first, batch.count as i32);
                first += batch.count as i32;
            }
        }
    }
}

fn decode(file: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(file);
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(graphics_error)?;
    let mut dots = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut dots).map_err(graphics_error)?;
    Ok((info.width, info.height, dots))
}

/// # Safety
/// The context has to be current, and there are four bytes for each dot.
unsafe fn picture(gl: &glow::Context, width: u32, height: u32, dots: &[u8]) -> Result<glow::Texture> {
    // SAFETY: as promised above.
    unsafe {
        let new = gl.create_texture().map_err(graphics_error)?;
        gl.bind_texture(glow::TEXTURE_2D, Some(new));
        for (name, value) in [(glow::TEXTURE_MIN_FILTER, glow::LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR), (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
        }
        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, width as i32, height as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(dots)));
        Ok(new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_have_four_bytes_a_dot() {
        for (sheet, file) in Sheet::PICTURES {
            let (width, height, dots) = decode(file).unwrap();
            assert_eq!(dots.len(), (width * height * 4) as usize, "{sheet:?}");
        }
    }

    /// Draws into nothing one could see, and saves what it would look like.
    struct Hidden(std::path::PathBuf);

    impl ApplicationHandler for Hidden {
        fn resumed(&mut self, events: &ActiveEventLoop) {
            let shown = Shown::open(events, Some(Place { x: 0, y: 0, width: 64, height: 64 }), None, false).unwrap();
            let gl = &shown.card.gl;
            let (width, height) = (1920, 1080);
            // SAFETY: the context is current, and the target has a picture.
            unsafe {
                let target = gl.create_framebuffer().unwrap();
                let into = picture(gl, width, height, &vec![0; (width * height * 4) as usize]).unwrap();
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target));
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(into), 0);
                assert_eq!(gl.check_framebuffer_status(glow::FRAMEBUFFER), glow::FRAMEBUFFER_COMPLETE);
            }
            for (seconds, plate) in [(3, "USBRIDGE"), (15, "PUNKTFNK"), (25, "SUNSHINE")] {
                let mut frames = Frames::new(Task { fps: 120, plate: plate.into() });
                let mut paint = Paint::default();
                let start = 1_794_159_000_000_000;
                let before = Instant::now();
                for n in 0..=seconds * 10 {
                    frames.draw(&mut paint, (width, height), start + n * 100_000);
                }
                println!("{seconds}: {:?} a frame", before.elapsed() / (seconds * 10) as u32);
                shown.card.draw(&paint, width as i32, height as i32);
                let mut dots = vec![0; (width * height * 4) as usize];
                // SAFETY: there is a place for every dot.
                unsafe {
                    gl.read_pixels(0, 0, width as i32, height as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut dots)));
                    assert_eq!(gl.get_error(), glow::NO_ERROR);
                }
                // The card begins at the bottom.
                let rows: Vec<u8> = dots.chunks(width as usize * 4).rev().flatten().copied().collect();
                let file = std::fs::File::create(self.0.join(format!("bench-{seconds}.png"))).unwrap();
                let mut encoder = png::Encoder::new(file, width, height);
                encoder.set_color(png::ColorType::Rgba);
                encoder.write_header().unwrap().write_image_data(&rows).unwrap();
                assert_eq!(rows[(1054 * width as usize + 30) * 4..][..3], [255; 3], "the first bar is white");
            }
            events.exit();
        }

        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    }

    #[test]
    #[ignore = "needs a graphics card; saves into the folder USBRIDGE_SCREENSHOTS"]
    fn a_card_draws_it() {
        let mut builder = EventLoop::builder();
        #[cfg(windows)]
        winit::platform::windows::EventLoopBuilderExtWindows::with_any_thread(&mut builder, true);
        #[cfg(target_os = "linux")]
        winit::platform::x11::EventLoopBuilderExtX11::with_any_thread(&mut builder, true);
        let folder = std::env::var_os("USBRIDGE_SCREENSHOTS").map_or_else(std::env::temp_dir, Into::into);
        builder.build().unwrap().run_app(&mut Hidden(folder)).unwrap();
    }
}
