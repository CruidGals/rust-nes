pub mod disconnected;
pub mod standard;

use bitflags::bitflags;

bitflags! {
    /// Controller input is in order of how it appears in the shift register.
    /// Makes it easy to just call bits() and load the snapshot inside
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Standard: u8 {
        const A      = 0b00000001;
        const B      = 0b00000010;
        const SELECT = 0b00000100;
        const START  = 0b00001000;
        const UP     = 0b00010000;
        const DOWN   = 0b00100000;
        const LEFT   = 0b01000000;
        const RIGHT  = 0b10000000;
    }
}

impl Standard {
    pub fn to_string(&self) -> String {
        match *self {
            Standard::A => "A".to_string(),
            Standard::B => "B".to_string(),
            Standard::SELECT => "Select".to_string(),
            Standard::START => "Start".to_string(),
            Standard::UP => "Up".to_string(),
            Standard::DOWN => "Down".to_string(),
            Standard::LEFT => "Left".to_string(),
            Standard::RIGHT => "Right".to_string(),
            _ => "".to_string(),
        }
    }
}

#[derive(Debug)]
pub enum ControllerInput {
    None, // Purpose is to mimic controller not plugged in
    Standard(Standard),
    // Add more options for the other controllers
}

pub trait Controller {
    /// Loads a snapshot of the controller state into its shift registers.
    /// This functionality differs for each controller, but loosely defines
    /// saving the controller state to be iterated on reads to $4016/4017
    fn load_snapshot(&mut self, strobe: bool);

    /// Polls the shift register to get the output. Generally the output
    /// should populate the one or more of these data lines:
    ///
    /// 7  bit  0
    /// ---- ----
    /// xxxD DDDD
    /// |||+-++++- Input data lines D4 D3 D2 D1 D0
    /// +++------- Open bus
    ///
    /// For purposes of this emulator, the 5 data bytes should be sent to the
    /// CPU, mimicking filling that part of the register rather than enabling
    /// each data line respectively.
    ///
    /// Also given the internal strobe value, either a static button value
    /// should be retrieved or the actual shift register values.
    fn poll(&mut self) -> u8;

    /// Given a polled state, update it. Each controller should assert that
    /// the incoming ControllerInput enum value is the one it accepts.
    fn update_state(&mut self, state: ControllerInput);
}

pub struct ConnectedControllers {
    pub controller_one: Box<dyn Controller>,
    pub controller_two: Box<dyn Controller>,
}

impl ConnectedControllers {
    pub fn new(controller_one: Box<dyn Controller>, controller_two: Box<dyn Controller>) -> Self {
        Self {
            controller_one,
            controller_two,
        }
    }
}
