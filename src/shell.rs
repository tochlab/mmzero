use std::collections::BTreeMap;
use std::ffi::CString;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{ViewportBuilder, ViewportCommand, ViewportId, ViewportInfo};
use glutin::config::{Config, ConfigTemplateBuilder};
use glutin::context::{
    ContextAttributes, ContextAttributesBuilder, GlProfile, NotCurrentContext,
    PossiblyCurrentContext,
};
use glutin::display::GetGlDisplay;
use glutin::prelude::*;
use glutin::surface::{Surface, SurfaceAttributesBuilder, SwapInterval, WindowSurface};
use raw_window_handle::{
    HasDisplayHandle as _, HasWindowHandle as _, RawDisplayHandle, RawWindowHandle,
};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use crate::app::App;
use crate::settings::{LoadedSettings, WindowGeometry};

const WINDOW_TITLE: &str = "mmzero";

const DEFAULT_WIDTH: f32 = 1180.0;

const DEFAULT_HEIGHT: f32 = 760.0;

const HIDDEN_REPAINT_INTERVAL: Duration = Duration::from_millis(100);

const MISSED_REDRAW_TIMEOUT: Duration = Duration::from_millis(250);

const REPAINT_DEBUG_INTERVAL: Duration = Duration::from_secs(2);

const REPAINT_DEBUG_MIN_FPS: f64 = 20.0;

type ShellResult<T> = Result<T, Box<dyn std::error::Error>>;

#[derive(Debug)]
pub(crate) enum UserEvent {
    Repaint { when: Instant, pass: u64 },
}

struct GlState {
    config: Config,
    current: Option<PossiblyCurrentContext>,
    not_current: Option<NotCurrentContext>,
    painter: Option<egui_glow::Painter>,
    swap_interval: SwapInterval,
    wayland: bool,
}

struct WindowState {
    surface: Surface<WindowSurface>,
    window: Arc<Window>,
    egui: egui_winit::State,
    clipboard: Option<arboard::Clipboard>,
}

#[derive(Clone, Copy)]
struct Geometry {
    width: f32,
    height: f32,
    x: Option<f32>,
    y: Option<f32>,
    maximized: bool,
}

impl Default for Geometry {
    fn default() -> Self {
        Self {
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            x: None,
            y: None,
            maximized: false,
        }
    }
}

impl From<Option<WindowGeometry>> for Geometry {
    fn from(geometry: Option<WindowGeometry>) -> Self {
        let Some(geometry) = geometry else {
            return Self::default();
        };
        Self {
            width: geometry.width,
            height: geometry.height,
            x: geometry.x,
            y: geometry.y,
            maximized: geometry.maximized,
        }
    }
}

impl Geometry {
    fn viewport(self) -> ViewportBuilder {
        let mut builder = ViewportBuilder::default()
            .with_title(WINDOW_TITLE)
            .with_inner_size([self.width, self.height])
            .with_min_inner_size([
                crate::settings::MIN_WINDOW_WIDTH,
                crate::settings::MIN_WINDOW_HEIGHT,
            ])
            .with_icon(Arc::new(crate::tray::window_icon()));
        if let (Some(x), Some(y)) = (self.x, self.y) {
            builder = builder.with_position([x, y]);
        }
        if self.maximized {
            builder = builder.with_maximized(true);
        }
        builder
    }
}

struct FrameOutcome {
    commands: Vec<ViewportCommand>,
    close_requested: bool,
}

struct Runner {
    ctx: egui::Context,
    app: App,
    gl: Option<GlState>,
    window: Option<WindowState>,
    viewport_info: ViewportInfo,
    geometry: Geometry,
    hidden: bool,
    quitting: bool,
    exited: bool,
    first_frame: bool,
    start: Instant,
    modifiers: winit::keyboard::ModifiersState,
    next_repaint: Option<Instant>,
    redraw_deadline: Option<Instant>,
    pending_deltas: egui::TexturesDelta,
    repaint_debug: bool,
    repaint_debug_frames: u64,
    repaint_debug_started: Instant,
    repaint_debug_causes: BTreeMap<String, usize>,
}

pub(crate) fn run(
    loaded: LoadedSettings,
    runtime: Arc<tokio::runtime::Runtime>,
) -> ShellResult<()> {
    let mut event_loop_builder = EventLoop::<UserEvent>::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS as _};
        event_loop_builder
            .with_activation_policy(ActivationPolicy::Regular)
            .with_default_menu(false);
    }
    let event_loop = event_loop_builder.build()?;
    let proxy = event_loop.create_proxy();
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    ctx.options_mut(|options| {
        options.max_passes = 2.try_into().expect("egui accepts exactly two passes");
    });
    ctx.add_font_provider(Arc::new(
        egui_system_font_provider::SystemFontProvider::new(),
    ));

    let repaint_proxy = proxy.clone();
    ctx.set_request_repaint_callback(move |info| {
        let Some(when) = Instant::now().checked_add(info.delay) else {
            return;
        };
        let _ = repaint_proxy.send_event(UserEvent::Repaint {
            when,
            pass: info.current_cumulative_pass_nr,
        });
    });

    let geometry = Geometry::from(loaded.values.window);
    let app = App::new(&ctx, runtime, loaded);
    let repaint_debug =
        repaint_debug_enabled(std::env::var("MMZERO_REPAINT_DEBUG").ok().as_deref());
    let mut runner = Runner {
        ctx,
        app,
        gl: None,
        window: None,
        viewport_info: ViewportInfo::default(),
        geometry,
        hidden: false,
        quitting: false,
        exited: false,
        first_frame: true,
        start: Instant::now(),
        modifiers: winit::keyboard::ModifiersState::empty(),
        next_repaint: None,
        redraw_deadline: None,
        pending_deltas: egui::TexturesDelta::default(),
        repaint_debug,
        repaint_debug_frames: 0,
        repaint_debug_started: Instant::now(),
        repaint_debug_causes: BTreeMap::new(),
    };
    let result = event_loop.run_app(&mut runner);
    if !runner.exited {
        runner.exited = true;
        runner.app.on_exit();
    }
    result?;
    Ok(())
}

impl Runner {
    fn is_wayland(event_loop: &ActiveEventLoop) -> bool {
        event_loop
            .display_handle()
            .is_ok_and(|handle| matches!(handle.as_raw(), RawDisplayHandle::Wayland(_)))
    }

    fn config_template() -> ConfigTemplateBuilder {
        ConfigTemplateBuilder::new()
            .prefer_hardware_accelerated(None)
            .with_transparency(false)
    }

    fn start(&mut self, event_loop: &ActiveEventLoop) -> ShellResult<()> {
        let ctx = self.ctx.clone();
        self.app.init_platform_controls(&ctx);
        let wayland = Self::is_wayland(event_loop);
        let builder = self.geometry.viewport();
        let attributes = egui_winit::apply_monitor_to_window_attributes(
            egui_winit::create_winit_window_attributes(&self.ctx, builder.clone()),
            &builder,
            event_loop,
        )
        .with_visible(false);
        let (window, config) = glutin_winit::DisplayBuilder::new()
            .with_preference(glutin_winit::ApiPreference::FallbackEgl)
            .with_window_attributes(Some(attributes))
            .build(event_loop, Self::config_template(), |mut configs| {
                configs
                    .next()
                    .expect("failed to find a matching configuration for creating glutin config")
            })?;
        let window = window.ok_or("glutin did not create a window")?;
        egui_winit::apply_viewport_builder_to_window(&self.ctx, &window, &builder);
        let not_current = create_context(&config, window.window_handle()?.as_raw())?;
        let swap_interval = if wayland {
            SwapInterval::DontWait
        } else {
            SwapInterval::Wait(NonZeroU32::MIN)
        };
        self.gl = Some(GlState {
            config,
            current: None,
            not_current: Some(not_current),
            painter: None,
            swap_interval,
            wayland,
        });
        self.attach_window(event_loop, window)?;
        if self.app.should_start_hidden() {
            self.hide_window();
        } else {
            self.run_frame(event_loop);
        }
        Ok(())
    }

    fn attach_window(&mut self, event_loop: &ActiveEventLoop, window: Window) -> ShellResult<()> {
        self.release_context();
        let window = Arc::new(window);
        let Some(gl) = self.gl.as_mut() else {
            return Err("the graphics context is not initialized".into());
        };
        let surface = create_surface(&gl.config, &window)?;
        let Some(not_current) = gl.not_current.take() else {
            return Err("the graphics context is not available".into());
        };
        let current = not_current.make_current(&surface)?;
        if let Err(error) = surface.set_swap_interval(&current, gl.swap_interval) {
            eprintln!("mmzero: failed to set the swap interval: {error}");
        }
        gl.current = Some(current);
        if gl.painter.is_none() {
            let painter = egui_glow::Painter::new(load_gl(&gl.config), "", None, false)
                .map_err(|error| error.to_string())?;
            gl.painter = Some(painter);
        }
        let Some(painter) = gl.painter.as_ref() else {
            return Err("the graphics painter is not available".into());
        };
        let max_texture_side = painter.max_texture_side();

        let mut egui = egui_winit::State::new(
            self.ctx.clone(),
            ViewportId::ROOT,
            &*window,
            Some(window.scale_factor() as f32),
            event_loop.system_theme(),
            Some(max_texture_side),
        );
        egui.set_clipboard_shortcuts(true);

        self.viewport_info = ViewportInfo::default();
        egui_winit::update_viewport_info(&mut self.viewport_info, &self.ctx, &window, true);
        let pixels_per_point = egui_winit::pixels_per_point(&self.ctx, &window);
        let info = self.viewport_info.clone();
        self.ctx.input_mut(|input| {
            input.raw.viewports.insert(ViewportId::ROOT, info);
            input.pixels_per_point = pixels_per_point;
        });

        self.window = Some(WindowState {
            surface,
            window: Arc::clone(&window),
            egui,
            clipboard: arboard::Clipboard::new().ok(),
        });
        self.first_frame = true;
        window.request_redraw();
        Ok(())
    }

    fn release_context(&mut self) {
        let Some(gl) = self.gl.as_mut() else {
            return;
        };
        let Some(current) = gl.current.take() else {
            return;
        };
        match current.make_not_current() {
            Ok(context) => gl.not_current = Some(context),
            Err(error) => eprintln!("mmzero: failed to release the graphics context: {error}"),
        }
    }

    fn remember_geometry(&mut self, window: &Window) {
        self.geometry.maximized = window.is_maximized();
        if self.geometry.maximized {
            return;
        }
        let scale = window.scale_factor();
        let inner = window.inner_size().to_logical::<f32>(scale);
        if inner.width >= crate::settings::MIN_WINDOW_WIDTH
            && inner.height >= crate::settings::MIN_WINDOW_HEIGHT
        {
            self.geometry.width = inner.width;
            self.geometry.height = inner.height;
        }
        if let Ok(position) = window.outer_position() {
            let position = position.to_logical::<f32>(scale);
            self.geometry.x = Some(position.x);
            self.geometry.y = Some(position.y);
        }
    }

    fn destroy_window(&mut self) {
        let Some(window) = self.window.take() else {
            return;
        };
        self.remember_geometry(&window.window);
        self.release_context();
        drop(window);
        self.redraw_deadline = None;
    }

    fn hide_window(&mut self) {
        self.hidden = true;
        self.app.set_window_hidden(true);
        self.next_repaint = Some(Instant::now());
        crate::tray::show_dock_icon(false);
        if self.gl.as_ref().is_some_and(|gl| gl.wayland) {
            self.destroy_window();
            self.viewport_info.focused = Some(false);
        } else if let Some(window) = self.window.as_ref() {
            window.window.set_visible(false);
        }
    }

    fn show_window(&mut self, event_loop: &ActiveEventLoop) {
        self.hidden = false;
        self.app.set_window_hidden(false);
        self.next_repaint = Some(Instant::now());
        crate::tray::show_dock_icon(true);
        if self.window.is_some() {
            if self.first_frame {
                self.run_frame(event_loop);
            } else if let Some(window) = self.window.as_ref() {
                window.window.set_visible(true);
                window.window.set_minimized(false);
                window.window.focus_window();
                window.window.request_redraw();
            }
            return;
        }
        if let Err(error) = self.create_window(event_loop) {
            eprintln!("mmzero: failed to show the window: {error}");
            self.hidden = true;
            self.app.set_window_hidden(true);
            return;
        }
        if self.first_frame {
            self.run_frame(event_loop);
        } else if let Some(window) = self.window.as_ref() {
            window.window.focus_window();
            window.window.request_redraw();
        }
    }

    fn create_window(&mut self, event_loop: &ActiveEventLoop) -> ShellResult<()> {
        let Some(gl) = self.gl.as_ref() else {
            return Err("the graphics context is not initialized".into());
        };
        let builder = self.geometry.viewport();
        let attributes = egui_winit::apply_monitor_to_window_attributes(
            egui_winit::create_winit_window_attributes(&self.ctx, builder.clone()),
            &builder,
            event_loop,
        )
        .with_visible(false);
        let window = glutin_winit::finalize_window(event_loop, attributes, &gl.config)?;
        egui_winit::apply_viewport_builder_to_window(&self.ctx, &window, &builder);
        self.attach_window(event_loop, window)
    }

    fn process_commands(&mut self, event_loop: &ActiveEventLoop, commands: Vec<ViewportCommand>) {
        let mut forward = Vec::new();
        for command in commands {
            match command {
                ViewportCommand::Close => self.quitting = true,
                ViewportCommand::CancelClose => {}
                ViewportCommand::Visible(visible) => {
                    if visible {
                        self.show_window(event_loop);
                    } else {
                        self.hide_window();
                    }
                }
                ViewportCommand::Focus => {
                    if let Some(window) = self.window.as_ref() {
                        window.window.set_minimized(false);
                        window.window.focus_window();
                    }
                }
                command => forward.push(command),
            }
        }
        if forward.is_empty() {
            return;
        }
        let Some(window) = self.window.as_mut() else {
            return;
        };
        let mut info = std::mem::take(&mut self.viewport_info);
        let mut actions = Vec::new();
        egui_winit::process_viewport_commands(
            &self.ctx,
            &mut info,
            forward,
            &window.window,
            &mut actions,
        );
        self.viewport_info = info;
        let mut pasted_files = Vec::new();
        let mut pasted = false;
        for action in actions {
            if let egui_winit::ActionRequested::Paste = action {
                let files = clipboard_files(window.clipboard.as_mut());
                match requested_paste(files, || {
                    requested_paste_event(window.egui.clipboard_text(), || {
                        window.egui.clipboard_image()
                    })
                }) {
                    Some(RequestedPaste::Files(files)) => {
                        pasted_files = files;
                        pasted = true;
                    }
                    Some(RequestedPaste::Event(event)) => {
                        window.egui.egui_input_mut().events.push(event);
                        pasted = true;
                    }
                    None => {}
                }
            }
        }
        if !pasted_files.is_empty() {
            self.app.queue_pasted_files(pasted_files);
            pasted = true;
        }
        if pasted {
            self.schedule_repaint(Instant::now());
        }
    }

    fn run_logic(&mut self, event_loop: &ActiveEventLoop) {
        if self.quitting {
            return;
        }
        let mut info = self.viewport_info.clone();
        if let Some(window) = self.window.as_ref() {
            egui_winit::update_viewport_info(&mut info, &self.ctx, &window.window, false);
        } else {
            info.focused = Some(false);
            info.minimized = Some(false);
            info.occluded = Some(false);
        }
        let close_requested = info.close_requested();
        let mut input = egui::RawInput {
            viewport_id: ViewportId::ROOT,
            focused: false,
            time: Some(self.start.elapsed().as_secs_f64()),
            ..Default::default()
        };
        input.viewports.insert(ViewportId::ROOT, info);
        self.viewport_info.events.clear();

        let output = self.ctx.run_logic(&input, |ctx| self.app.logic(ctx));
        if let Some(window) = self.window.as_mut() {
            window.egui.handle_platform_output_with_event_loop(
                &window.window,
                event_loop,
                output.platform_output,
            );
        }
        let commands = output
            .viewport_commands
            .get(&ViewportId::ROOT)
            .cloned()
            .unwrap_or_default();
        let canceled = commands.contains(&ViewportCommand::CancelClose);
        self.process_commands(event_loop, commands);
        if close_requested && !canceled {
            self.quitting = true;
        }
        if self.quitting {
            self.finish(event_loop);
        }
    }

    fn run_frame(&mut self, event_loop: &ActiveEventLoop) {
        if self.quitting || self.hidden {
            return;
        }
        if self.is_minimized() {
            self.run_logic(event_loop);
            return;
        }
        let Some(outcome) = self.frame_pass(event_loop) else {
            return;
        };
        self.log_repaint_debug();

        self.viewport_info.events.clear();
        let canceled = outcome.commands.contains(&ViewportCommand::CancelClose);
        self.process_commands(event_loop, outcome.commands);
        if outcome.close_requested && !canceled {
            self.quitting = true;
        }
        if self.quitting {
            self.finish(event_loop);
        }
    }

    fn log_repaint_debug(&mut self) {
        if !self.repaint_debug {
            return;
        }
        self.repaint_debug_frames += 1;
        for cause in self.ctx.repaint_causes() {
            *self
                .repaint_debug_causes
                .entry(cause.to_string())
                .or_default() += 1;
        }
        let now = Instant::now();
        let elapsed = now.duration_since(self.repaint_debug_started);
        if elapsed < REPAINT_DEBUG_INTERVAL {
            return;
        }
        let fps = self.repaint_debug_frames as f64 / elapsed.as_secs_f64();
        self.repaint_debug_frames = 0;
        self.repaint_debug_started = now;
        let mut causes = self
            .repaint_debug_causes
            .iter()
            .map(|(cause, count)| (*count, cause.clone()))
            .collect::<Vec<_>>();
        causes.sort_by_key(|(count, cause)| (std::cmp::Reverse(*count), cause.clone()));
        let causes = if causes.is_empty() {
            "none".to_owned()
        } else {
            causes
                .into_iter()
                .take(8)
                .map(|(count, cause)| format!("{cause} x{count}"))
                .collect::<Vec<_>>()
                .join("; ")
        };
        self.repaint_debug_causes.clear();
        if fps >= REPAINT_DEBUG_MIN_FPS {
            eprintln!(
                "mmzero repaint debug: {fps:.1} fps; {}; causes: {causes}",
                self.app.repaint_debug_summary()
            );
        }
    }

    fn frame_pass(&mut self, event_loop: &ActiveEventLoop) -> Option<FrameOutcome> {
        let window = self.window.as_mut()?;
        egui_winit::update_viewport_info(&mut self.viewport_info, &self.ctx, &window.window, false);

        let mut raw_input = window.egui.take_egui_input(&window.window);
        raw_input.time = Some(self.start.elapsed().as_secs_f64());
        raw_input
            .viewports
            .insert(ViewportId::ROOT, self.viewport_info.clone());
        let close_requested = raw_input.viewport().close_requested();

        let output = self.ctx.run_ui(raw_input, |ui| {
            self.app.logic(ui.ctx());
            self.app.ui(ui);
        });

        window.egui.handle_platform_output_with_event_loop(
            &window.window,
            event_loop,
            output.platform_output,
        );
        let pixels_per_point = output.pixels_per_point;
        let primitives = self.ctx.tessellate(output.shapes, pixels_per_point);
        let size: [u32; 2] = window.window.inner_size().into();
        let clear_color = clear_color(&self.ctx);

        self.pending_deltas.append(output.textures_delta);
        if let Some(gl) = self.gl.as_mut()
            && gl.current.is_some()
            && let Some(painter) = gl.painter.as_mut()
        {
            painter.clear(size, clear_color);
            painter.paint_and_update_textures(
                size,
                pixels_per_point,
                &primitives,
                &mut self.pending_deltas,
            );
        }

        window.window.pre_present_notify();
        if let Some(gl) = self.gl.as_ref().and_then(|gl| gl.current.as_ref())
            && let Err(error) = window.surface.swap_buffers(gl)
        {
            eprintln!("mmzero: failed to present the frame: {error}");
        }
        if self.first_frame {
            self.first_frame = false;
            window.window.set_visible(true);
            if !self.hidden {
                window.window.focus_window();
            }
        }

        let viewport = output.viewport_output.get(&ViewportId::ROOT)?;
        Some(FrameOutcome {
            commands: viewport.commands.clone(),
            close_requested,
        })
    }

    fn finish(&mut self, event_loop: &ActiveEventLoop) {
        if self.exited {
            return;
        }
        self.exited = true;
        self.app.on_exit();
        self.destroy_painter();
        self.destroy_window();
        event_loop.exit();
    }

    fn destroy_painter(&mut self) {
        let Some(gl) = self.gl.as_mut() else {
            return;
        };
        if gl.current.is_none() {
            return;
        }
        if let Some(painter) = gl.painter.as_mut() {
            painter.destroy();
        }
    }

    fn schedule_repaint(&mut self, when: Instant) {
        let when = if self.hidden {
            when.max(Instant::now() + HIDDEN_REPAINT_INTERVAL)
        } else {
            when
        };
        self.next_repaint = Some(
            self.next_repaint
                .map_or(when, |scheduled| scheduled.min(when)),
        );
    }

    fn check_repaints(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        if self.redraw_deadline.is_some_and(|deadline| deadline <= now) {
            self.redraw_deadline = None;
            self.run_logic(event_loop);
        }
        if self.next_repaint.is_some_and(|when| when <= now) {
            self.next_repaint = None;
            if let (false, false, Some(window)) =
                (self.hidden, self.is_minimized(), self.window.as_ref())
            {
                window.window.request_redraw();
                let deadline = now + MISSED_REDRAW_TIMEOUT;
                self.redraw_deadline.get_or_insert(deadline);
            } else {
                self.run_logic(event_loop);
            }
        }
        event_loop.set_control_flow(
            match earliest_instant(self.next_repaint, self.redraw_deadline) {
                Some(next) => ControlFlow::WaitUntil(next),
                None => ControlFlow::Wait,
            },
        );
    }

    fn is_minimized(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|window| window.window.is_minimized().unwrap_or(false))
    }

    fn resize_surface(&mut self, size: PhysicalSize<u32>) {
        let (Some(window), Some(gl)) = (self.window.as_ref(), self.gl.as_ref()) else {
            return;
        };
        let Some(context) = gl.current.as_ref() else {
            return;
        };
        window.surface.resize(
            context,
            NonZeroU32::new(size.width).unwrap_or(NonZeroU32::MIN),
            NonZeroU32::new(size.height).unwrap_or(NonZeroU32::MIN),
        );
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.destroy_painter();
        self.destroy_window();
        self.pending_deltas.clear();
    }
}

fn repaint_debug_enabled(value: Option<&str>) -> bool {
    matches!(
        value.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

impl ApplicationHandler<UserEvent> for Runner {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gl.is_none() {
            if let Err(error) = self.start(event_loop) {
                eprintln!("mmzero: failed to initialize the window: {error}");
                self.quitting = true;
                self.finish(event_loop);
                return;
            }
        } else if self.window.is_none()
            && !self.hidden
            && let Err(error) = self.create_window(event_loop)
        {
            eprintln!("mmzero: failed to create the window: {error}");
            self.quitting = true;
            self.finish(event_loop);
            return;
        }
        self.schedule_repaint(Instant::now());
        self.check_repaints(event_loop);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if self
            .window
            .as_ref()
            .is_none_or(|window| window.window.id() != window_id)
        {
            return;
        }
        if let WindowEvent::ModifiersChanged(modifiers) = &event {
            self.modifiers = modifiers.state();
        }
        if let WindowEvent::KeyboardInput {
            event: key_event, ..
        } = &event
            && is_paste_shortcut(
                self.modifiers,
                key_event.state,
                &key_event.logical_key,
                key_event.physical_key,
            )
            && let Some(window) = self.window.as_mut()
            && let Some(files) = clipboard_files(window.clipboard.as_mut())
        {
            self.app.queue_pasted_files(files);
            self.schedule_repaint(Instant::now());
            self.check_repaints(event_loop);
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                self.viewport_info.events.push(egui::ViewportEvent::Close);
                self.schedule_repaint(Instant::now());
            }
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    self.resize_surface(size);
                    self.schedule_repaint(Instant::now());
                }
            }
            WindowEvent::Occluded(occluded) => {
                self.viewport_info.occluded = Some(occluded);
            }
            WindowEvent::RedrawRequested => {
                self.redraw_deadline = None;
                self.run_frame(event_loop);
            }
            WindowEvent::Destroyed => {
                self.release_context();
                self.window = None;
                self.quitting = true;
                self.finish(event_loop);
            }
            event => {
                let Some(window) = self.window.as_mut() else {
                    return;
                };
                let response = window.egui.on_window_event(&window.window, &event);
                if response.repaint {
                    self.schedule_repaint(Instant::now());
                }
            }
        }
        self.check_repaints(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Repaint { when, pass } => {
                let current = self.ctx.cumulative_pass_nr_for(ViewportId::ROOT);
                if current == pass || current == pass.saturating_add(1) {
                    self.schedule_repaint(when);
                }
            }
        }
        self.check_repaints(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.check_repaints(event_loop);
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if !self.exited {
            self.exited = true;
            self.app.on_exit();
        }
    }
}

fn earliest_instant(first: Option<Instant>, second: Option<Instant>) -> Option<Instant> {
    match (first, second) {
        (Some(first), Some(second)) => Some(first.min(second)),
        (first, second) => first.or(second),
    }
}

fn load_gl(config: &Config) -> Arc<glow::Context> {
    let display = config.display();
    Arc::new(unsafe {
        glow::Context::from_loader_function(|name| {
            let name = CString::new(name).expect("GL symbol names contain no NUL bytes");
            display.get_proc_address(&name)
        })
    })
}

enum RequestedPaste {
    Files(Vec<PathBuf>),
    Event(egui::Event),
}

fn clipboard_files(clipboard: Option<&mut arboard::Clipboard>) -> Option<Vec<PathBuf>> {
    let files = clipboard?.get().file_list().ok()?;
    (!files.is_empty()).then_some(files)
}

fn requested_paste(
    files: Option<Vec<PathBuf>>,
    fallback: impl FnOnce() -> Option<egui::Event>,
) -> Option<RequestedPaste> {
    if let Some(files) = files {
        return Some(RequestedPaste::Files(files));
    }
    fallback().map(RequestedPaste::Event)
}

fn requested_paste_event(
    text: Option<String>,
    image: impl FnOnce() -> Option<egui::ColorImage>,
) -> Option<egui::Event> {
    if let Some(text) = text {
        let text = text.replace("\r\n", "\n");
        return (!text.is_empty()).then_some(egui::Event::Paste(text));
    }
    image().map(|image| egui::Event::PasteImage(Arc::new(image)))
}

fn is_paste_shortcut(
    modifiers: winit::keyboard::ModifiersState,
    state: winit::event::ElementState,
    logical_key: &winit::keyboard::Key,
    physical_key: winit::keyboard::PhysicalKey,
) -> bool {
    if state != winit::event::ElementState::Pressed {
        return false;
    }
    let active_key = match logical_key {
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Paste) => Some(egui::Key::Paste),
        winit::keyboard::Key::Character(text) => egui::Key::from_name(text),
        _ => None,
    }
    .or(match physical_key {
        winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::KeyV) => Some(egui::Key::V),
        winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::Paste) => {
            Some(egui::Key::Paste)
        }
        winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::Insert) => {
            Some(egui::Key::Insert)
        }
        _ => None,
    });
    let Some(active_key) = active_key else {
        return false;
    };
    let command = if cfg!(target_os = "macos") {
        modifiers.super_key()
    } else {
        modifiers.control_key()
    };
    let command_only = command && !modifiers.alt_key() && !modifiers.shift_key();
    active_key == egui::Key::Paste
        || (command_only && active_key == egui::Key::V)
        || (cfg!(target_os = "windows") && modifiers.shift_key() && active_key == egui::Key::Insert)
}

fn context_attributes(raw: RawWindowHandle) -> [ContextAttributes; 3] {
    let raw = Some(raw);
    [
        ContextAttributesBuilder::new().build(raw),
        ContextAttributesBuilder::new()
            .with_context_api(glutin::context::ContextApi::Gles(None))
            .build(raw),
        ContextAttributesBuilder::new()
            .with_profile(GlProfile::Compatibility)
            .build(raw),
    ]
}

fn create_context(config: &Config, raw: RawWindowHandle) -> ShellResult<NotCurrentContext> {
    let mut last_error = None;
    for attributes in context_attributes(raw) {
        match unsafe { config.display().create_context(config, &attributes) } {
            Ok(context) => return Ok(context),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error
        .map(|error| error.to_string())
        .unwrap_or_else(|| "failed to create a graphics context".to_owned())
        .into())
}

fn create_surface(config: &Config, window: &Window) -> ShellResult<Surface<WindowSurface>> {
    let size = window.inner_size();
    let attributes = SurfaceAttributesBuilder::<WindowSurface>::new().build(
        window.window_handle()?.as_raw(),
        NonZeroU32::new(size.width).unwrap_or(NonZeroU32::MIN),
        NonZeroU32::new(size.height).unwrap_or(NonZeroU32::MIN),
    );
    Ok(unsafe {
        config
            .display()
            .create_window_surface(config, &attributes)?
    })
}

fn clear_color(ctx: &egui::Context) -> [f32; 4] {
    ctx.global_style()
        .visuals
        .panel_fill
        .to_normalized_gamma_f32()
}

#[cfg(test)]
#[path = "tests/shell.rs"]
mod tests;
