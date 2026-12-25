//! Pins of the head card. To change one, edit only this file: the `gpioN` number next to the job on the left is all it takes.
//! Their counterparts on the main board: `firmware/pico/grblhal/my_machine_map.h`. The two pins of the serial line (0, 1) belong to `uart0`; other
//! pairs: 12/13 or 16/17.
//!
//! Every pin is 3.3 V; never connect 5 V, 24 V or the plasma source to one directly.
//! What each pin is wired to, and the free ones: `docs/pins/head-pico.md` (a test compares it with this file).

use crate::hal::gpio::{
    DynPinId, FunctionSioInput, FunctionSioOutput, FunctionUart, Pin, PinState, Pins, PullDown, PullNone, PullUp,
    bank0::{Gpio0, Gpio1},
};

pub type Output = Pin<DynPinId, FunctionSioOutput, PullDown>;
pub type Input<P> = Pin<DynPinId, FunctionSioInput, P>;

pub struct Board {
    pub serial: (Pin<Gpio0, FunctionUart, PullNone>, Pin<Gpio1, FunctionUart, PullUp>),
    pub cut: Input<PullDown>,
    pub ready: Output,
    pub healthy: Output,
    pub estop: Input<PullUp>,
    pub step: Output,
    pub dir: Output,
    pub torch: Output,
    pub arc: Input<PullUp>,
    pub sheet: Input<PullUp>,
    pub crash: Input<PullUp>,
    pub top: Input<PullUp>,
}

impl Board {
    pub fn new(p: Pins) -> Self {
        macro_rules! output {
            ($pin:expr, $level:ident) => {
                $pin.into_push_pull_output_in_state(PinState::$level).into_pull_type().into_dyn_pin()
            };
        }
        let _enable: Output = output!(p.gpio8, Low); // always on: the motor holds the torch up
        Self {
            serial: (p.gpio0.reconfigure(), p.gpio1.reconfigure()),
            cut: p.gpio2.into_pull_down_input().into_dyn_pin(),
            ready: output!(p.gpio3, Low),
            healthy: output!(p.gpio4, Low),
            estop: p.gpio5.into_pull_up_input().into_dyn_pin(),
            step: output!(p.gpio6, Low),
            dir: output!(p.gpio7, Low),
            torch: output!(p.gpio10, Low),
            arc: p.gpio11.into_pull_up_input().into_dyn_pin(),
            sheet: p.gpio12.into_pull_up_input().into_dyn_pin(),
            crash: p.gpio13.into_pull_up_input().into_dyn_pin(),
            top: p.gpio14.into_pull_up_input().into_dyn_pin(),
        }
    }
}
