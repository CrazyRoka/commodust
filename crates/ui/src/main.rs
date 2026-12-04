mod input;
mod pacer;

use ::keyboard::C64Key;
use iced::{
    ContentFit, Element, Length, Subscription, Task as Command,
    keyboard::{
        self,
        key::{Code, Physical},
    },
    time,
    widget::{
        Space, button, column, container,
        image::{self as iced_image, FilterMethod},
        pick_list, row, text,
    },
};
use std::{
    fmt::Display,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use system::{JoystickButton, JoystickPort, Prg, System};
use vic::VideoStandard;

use crate::{
    input::KeyboardMapper,
    pacer::{FramePacer, NTSC_FRAME_DURATION, PAL_FRAME_DURATION},
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum MachineModel {
    Pal,
    Ntsc,
}

impl Display for MachineModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Pal => "C64 PAL (50Hz)",
            Self::Ntsc => "C64 NTSC (60Hz)",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum JoystickMode {
    Off,
    Port1,
    Port2,
}

impl Display for JoystickMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Off => "Off",
            Self::Port1 => "Port 1",
            Self::Port2 => "Port 2",
        })
    }
}

impl JoystickMode {
    fn port(&self) -> Option<JoystickPort> {
        match self {
            Self::Off => None,
            Self::Port1 => Some(JoystickPort::Port1),
            Self::Port2 => Some(JoystickPort::Port2),
        }
    }
}

const SIDEBAR_WIDTH: f32 = 200.0;

// Full raster dimensions
const PAL_WIDTH: usize = 504;
const PAL_HEIGHT: usize = 312;
const NTSC_WIDTH: usize = 520;
const NTSC_HEIGHT: usize = 263;

// -----------------------------------------------------------------------------
// The Canonical 16-Color C64 Palette (Pepto Palette) in RGBA8
// -----------------------------------------------------------------------------
const C64_PALETTE_RGBA: [[u8; 4]; 16] = [
    [0x00, 0x00, 0x00, 0xFF], // 0: Black
    [0xFF, 0xFF, 0xFF, 0xFF], // 1: White
    [0x88, 0x00, 0x00, 0xFF], // 2: Red
    [0xAA, 0xFF, 0xEE, 0xFF], // 3: Cyan
    [0xCC, 0x44, 0xCC, 0xFF], // 4: Purple
    [0x00, 0xCC, 0x55, 0xFF], // 5: Green
    [0x00, 0x00, 0xAA, 0xFF], // 6: Blue
    [0xEE, 0xEE, 0x77, 0xFF], // 7: Yellow
    [0xDD, 0x88, 0x55, 0xFF], // 8: Orange
    [0x66, 0x44, 0x00, 0xFF], // 9: Brown
    [0xFF, 0x77, 0x77, 0xFF], // 10: Light Red
    [0x33, 0x33, 0x33, 0xFF], // 11: Dark Gray
    [0x77, 0x77, 0x77, 0xFF], // 12: Medium Gray
    [0xAA, 0xFF, 0x66, 0xFF], // 13: Light Green
    [0x00, 0x88, 0xFF, 0xFF], // 14: Light Blue
    [0xBB, 0xBB, 0xBB, 0xFF], // 15: Light Gray
];

pub fn main() -> iced::Result {
    iced::application(EmulatorApp::new, EmulatorApp::update, EmulatorApp::view)
        .subscription(EmulatorApp::subscription)
        .window_size((
            PAL_WIDTH as f32 * 1.5 + SIDEBAR_WIDTH,
            PAL_HEIGHT as f32 * 2.5,
        ))
        .title(EmulatorApp::title)
        .run()
}

// -----------------------------------------------------------------------------
// Shared State between Emulator Thread and UI
// -----------------------------------------------------------------------------
struct SharedState {
    frame_buffer: Vec<u8>, // RGBA8 buffer for Iced Image
    current_fps: f32,
    width: u32,
    height: u32,
    frame_dirty: bool,
}

// Commands sent from UI -> Emulator Thread
enum EmuCommand {
    LoadPrg(PathBuf),
    Restart,
    ToggleFpsLimit,
    SetModel(MachineModel),
    JoystickButton(JoystickPort, JoystickButton, bool),
    ResetJoysticks,
    KeyDown(C64Key),
    KeyUp(C64Key),
    Restore(bool),
}

// -----------------------------------------------------------------------------
// Iced UI Application
// -----------------------------------------------------------------------------
struct EmulatorApp {
    shared_state: Arc<Mutex<SharedState>>,
    command_tx: std::sync::mpsc::Sender<EmuCommand>,
    unlimited_fps: bool,
    filter_method: FilterMethod,
    selected_model: MachineModel,
    keyboard_mapper: KeyboardMapper,
    joystick_mode: JoystickMode,
    frame_handle: iced_image::Handle,
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    LoadPrgPressed,
    PrgLoaded(Option<PathBuf>),
    ModelSelected(MachineModel),
    JoystickModeSelected(JoystickMode),
    RestartPressed,
    ToggleFpsPressed,
    ToggleFilterMethod,
    EventProcessed(iced::Event),
}

impl EmulatorApp {
    fn new() -> (Self, Command<Message>) {
        let (command_tx, command_rx) = std::sync::mpsc::channel();
        let shared_state = Arc::new(Mutex::new(SharedState {
            frame_buffer: vec![0; PAL_WIDTH * PAL_HEIGHT * 4],
            current_fps: 0.0,
            width: PAL_WIDTH as u32,
            height: PAL_HEIGHT as u32,
            frame_dirty: false,
        }));

        // Spawn Emulator Thread
        std::thread::spawn({
            let state_clone = Arc::clone(&shared_state);
            move || run_emulator_thread(command_rx, state_clone)
        });

        (
            Self {
                shared_state,
                command_tx,
                unlimited_fps: false,
                filter_method: FilterMethod::Nearest,
                selected_model: MachineModel::Pal,
                keyboard_mapper: KeyboardMapper::new(),
                joystick_mode: JoystickMode::Off,
                frame_handle: iced_image::Handle::from_rgba(
                    PAL_WIDTH as u32,
                    PAL_HEIGHT as u32,
                    vec![0; PAL_WIDTH * PAL_HEIGHT * 4],
                ),
            },
            Command::none(),
        )
    }

    fn title(&self) -> String {
        let state = self.shared_state.lock().unwrap();
        format!("Commodore 64 Emulator - FPS: {:.1}", state.current_fps)
    }

    fn update(&mut self, message: Message) -> Command<Message> {
        match message {
            Message::ModelSelected(model) => {
                self.selected_model = model.clone();
                let _ = self.command_tx.send(EmuCommand::SetModel(model));
            }
            Message::RestartPressed => {
                let _ = self.command_tx.send(EmuCommand::Restart);
            }
            Message::ToggleFpsPressed => {
                self.unlimited_fps = !self.unlimited_fps;
                let _ = self.command_tx.send(EmuCommand::ToggleFpsLimit);
            }
            Message::ToggleFilterMethod => {
                self.filter_method = match self.filter_method {
                    FilterMethod::Nearest => FilterMethod::Linear,
                    FilterMethod::Linear => FilterMethod::Nearest,
                };
            }
            Message::EventProcessed(iced::Event::Keyboard(event)) => match event {
                keyboard::Event::KeyPressed {
                    physical_key: Physical::Code(code),
                    ..
                } => {
                    if code == Code::F12 {
                        self.unlimited_fps = !self.unlimited_fps;
                        let _ = self.command_tx.send(EmuCommand::ToggleFpsLimit);
                    } else if let (Some(port), Some(button)) =
                        (self.joystick_mode.port(), map_joystick_button(code))
                    {
                        let _ = self
                            .command_tx
                            .send(EmuCommand::JoystickButton(port, button, true));
                    } else {
                        match self.keyboard_mapper.handle_key_pressed(code) {
                            input::KeyboardEvent::None => {}
                            input::KeyboardEvent::Restore => {
                                let _ = self.command_tx.send(EmuCommand::Restore(true));
                            }
                            input::KeyboardEvent::One(key) => {
                                let _ = self.command_tx.send(EmuCommand::KeyDown(key));
                            }
                            input::KeyboardEvent::Two(key1, key2) => {
                                let _ = self.command_tx.send(EmuCommand::KeyDown(key1));
                                let _ = self.command_tx.send(EmuCommand::KeyDown(key2));
                            }
                        }
                    }
                }
                keyboard::Event::KeyReleased {
                    physical_key: Physical::Code(code),
                    ..
                } => {
                    if code == Code::F12 {
                    } else if let (Some(port), Some(button)) =
                        (self.joystick_mode.port(), map_joystick_button(code))
                    {
                        let _ = self
                            .command_tx
                            .send(EmuCommand::JoystickButton(port, button, false));
                    } else {
                        match self.keyboard_mapper.handle_key_released(code) {
                            input::KeyboardEvent::None => {}
                            input::KeyboardEvent::Restore => {
                                let _ = self.command_tx.send(EmuCommand::Restore(false));
                            }
                            input::KeyboardEvent::One(key) => {
                                let _ = self.command_tx.send(EmuCommand::KeyUp(key));
                            }
                            input::KeyboardEvent::Two(key1, key2) => {
                                let _ = self.command_tx.send(EmuCommand::KeyUp(key1));
                                let _ = self.command_tx.send(EmuCommand::KeyUp(key2));
                            }
                        }
                    }
                }
                _ => {}
            },
            Message::LoadPrgPressed => {
                return Command::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .add_filter("C64 Program (*.prg)", &["prg", "PRG"])
                            .pick_file()
                            .await
                            .map(|handle| handle.path().to_path_buf())
                    },
                    Message::PrgLoaded,
                );
            }
            Message::PrgLoaded(Some(path)) => {
                let _ = self.command_tx.send(EmuCommand::LoadPrg(path));
            }
            Message::PrgLoaded(None) => {}
            Message::JoystickModeSelected(joystick_mode) => {
                self.joystick_mode = joystick_mode.clone();
                let _ = self.command_tx.send(EmuCommand::ResetJoysticks);
            }
            Message::Tick => {
                let mut state = self.shared_state.lock().unwrap();

                if state.frame_dirty {
                    state.frame_dirty = false;
                    self.frame_handle = iced_image::Handle::from_rgba(
                        state.width,
                        state.height,
                        state.frame_buffer.clone(),
                    );
                }
            }

            _ => {}
        }
        Command::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let current_fps = self.shared_state.lock().unwrap().current_fps;

        // Sidebar Control Panel
        let sidebar = column![
            text(format!("{}", self.selected_model)).size(22),
            Space::new().height(Length::Fixed(20.0)),
            text("Standard:"),
            pick_list(
                vec![MachineModel::Pal, MachineModel::Ntsc],
                Some(self.selected_model.clone()),
                Message::ModelSelected
            )
            .width(Length::Fill),
            text("Joystick Mode:"),
            pick_list(
                vec![JoystickMode::Off, JoystickMode::Port1, JoystickMode::Port2],
                Some(self.joystick_mode.clone()),
                Message::JoystickModeSelected,
            )
            .width(Length::Fill),
            Space::new().height(Length::Fixed(20.0)),
            button(text("Load PRG..."))
                .width(Length::Fill)
                .on_press(Message::LoadPrgPressed),
            Space::new().height(Length::Fixed(10.0)),
            button(text("Restart"))
                .width(Length::Fill)
                .on_press(Message::RestartPressed),
            Space::new().height(Length::Fixed(10.0)),
            button(text(if self.unlimited_fps {
                "Lock FPS"
            } else {
                "Unlock FPS (Fast)"
            }))
            .width(Length::Fill)
            .on_press(Message::ToggleFpsPressed),
            Space::new().height(Length::Fixed(10.0)),
            button(text(match self.filter_method {
                FilterMethod::Nearest => "Filter: Nearest",
                FilterMethod::Linear => "Filter: Linear",
            }))
            .width(Length::Fill)
            .on_press(Message::ToggleFilterMethod),
            Space::new().height(Length::Fill),
            text(format!("FPS: {:.1}", current_fps)).size(14),
        ]
        .width(Length::Fixed(SIDEBAR_WIDTH))
        .padding(15)
        .spacing(10);

        // Emulator Screen
        let screen = container(
            iced_image::Image::new(self.frame_handle.clone())
                .width(Length::Fill)
                .height(Length::Fill)
                .content_fit(ContentFit::Contain)
                .filter_method(self.filter_method),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::alignment::Alignment::Center)
        .align_y(iced::alignment::Alignment::Center);

        row![sidebar, screen].into()
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            time::every(Duration::from_millis(16)).map(|_| Message::Tick),
            iced::event::listen().map(Message::EventProcessed),
        ])
    }
}

// -----------------------------------------------------------------------------
// Core Emulator Background Thread
// -----------------------------------------------------------------------------
fn run_emulator_thread(
    rx: std::sync::mpsc::Receiver<EmuCommand>,
    shared_state: Arc<Mutex<SharedState>>,
) {
    let mut model = MachineModel::Pal;
    let mut system = System::new(VideoStandard::Pal);

    if let Some(path) = std::env::args().nth(1)
        && let Ok(bytes) = std::fs::read(&path)
        && let Ok(prg) = Prg::from_bytes(&bytes)
    {
        // Wait 2.5 seconds for Kernal to boot before injecting
        for _ in 0..(312 * 63 * 125) {
            system.tick();
        }
        system.load_prg(&prg, true);
    }

    let mut unlimited_fps = false;
    let mut frame_count = 0;
    let mut last_fps_update = Instant::now();
    let mut pacer = FramePacer::new(
        Instant::now(),
        match model {
            MachineModel::Pal => PAL_FRAME_DURATION,
            MachineModel::Ntsc => NTSC_FRAME_DURATION,
        },
    );

    loop {
        // Handle UI Commands
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                EmuCommand::LoadPrg(path) => {
                    if let Ok(bytes) = std::fs::read(&path)
                        && let Ok(prg) = Prg::from_bytes(&bytes)
                    {
                        system.load_prg(&prg, true);
                    }
                }
                EmuCommand::Restart => {
                    system = System::new(match model {
                        MachineModel::Pal => VideoStandard::Pal,
                        MachineModel::Ntsc => VideoStandard::Ntsc,
                    });
                    pacer.reset(Instant::now());
                }
                EmuCommand::ToggleFpsLimit => {
                    unlimited_fps = !unlimited_fps;
                    pacer.reset(Instant::now());
                }
                EmuCommand::SetModel(m) => {
                    model = m;
                    system = System::new(match model {
                        MachineModel::Pal => VideoStandard::Pal,
                        MachineModel::Ntsc => VideoStandard::Ntsc,
                    });
                    pacer.set_frame_duration(
                        Instant::now(),
                        match model {
                            MachineModel::Pal => PAL_FRAME_DURATION,
                            MachineModel::Ntsc => NTSC_FRAME_DURATION,
                        },
                    );
                }
                EmuCommand::ResetJoysticks => {
                    system.reset_joysticks();
                }
                EmuCommand::KeyDown(code) => {
                    system.press_key(&code);
                }
                EmuCommand::KeyUp(code) => {
                    system.release_key(&code);
                }
                EmuCommand::Restore(pressed) => {
                    system.set_restore(pressed);
                }
                EmuCommand::JoystickButton(port, button, pressed) => {
                    system.set_joystick_button(port, button, pressed);
                }
            }
        }

        // ---------------------------------------------------------------------
        // Run Exactly 1 Frame Worth of Cycles
        // ---------------------------------------------------------------------
        let cycles_per_frame = match model {
            MachineModel::Pal => PAL_HEIGHT * 63,   // 19,656 cycles
            MachineModel::Ntsc => NTSC_HEIGHT * 65, // 17,095 cycles
        };

        for _ in 0..cycles_per_frame {
            system.tick();
        }

        // ---------------------------------------------------------------------
        // Convert VIC-II Color Indices to RGBA8 Framebuffer
        // ---------------------------------------------------------------------
        let mut state = shared_state.lock().unwrap();
        if !unlimited_fps || !state.frame_dirty {
            let (width, height) = match model {
                MachineModel::Pal => (PAL_WIDTH as u32, PAL_HEIGHT as u32),
                MachineModel::Ntsc => (NTSC_WIDTH as u32, NTSC_HEIGHT as u32),
            };

            let vic_buffer = system.bus.vic().framebuffer();

            state.width = width;
            state.height = height;
            state.frame_dirty = true;

            // Re-allocate only if dimensions changed (e.g. PAL <-> NTSC)
            let required_len = vic_buffer.len() * 4;
            if state.frame_buffer.len() != required_len {
                state.frame_buffer = vec![0; required_len];
            }

            // Translate 4-bit C64 color index -> RGBA
            for (idx, &color_idx) in vic_buffer.iter().enumerate() {
                let rgba = C64_PALETTE_RGBA[(color_idx & 0x0F) as usize];
                let out_offset = idx * 4;
                state.frame_buffer[out_offset..out_offset + 4].copy_from_slice(&rgba);
            }
        }

        // FPS calculation
        frame_count += 1;
        let elapsed = last_fps_update.elapsed();
        if elapsed.as_secs_f32() >= 0.5 {
            let fps = frame_count as f32 / elapsed.as_secs_f32();
            state.current_fps = fps;
            frame_count = 0;
            last_fps_update = Instant::now();
        }
        drop(state);

        // Throttle to 50Hz (PAL: 20ms) or 60Hz (NTSC: 16.6ms)
        if !unlimited_fps && let Some(duration) = pacer.next_sleep(Instant::now()) {
            std::thread::sleep(duration);
        }
    }
}

fn map_joystick_button(code: Code) -> Option<JoystickButton> {
    match code {
        Code::ArrowLeft => Some(JoystickButton::Left),
        Code::ArrowRight => Some(JoystickButton::Right),
        Code::ArrowUp => Some(JoystickButton::Up),
        Code::ArrowDown => Some(JoystickButton::Down),
        Code::Space | Code::ControlLeft | Code::ControlRight => Some(JoystickButton::Fire),
        _ => None,
    }
}
