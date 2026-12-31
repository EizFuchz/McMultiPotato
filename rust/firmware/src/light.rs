//! The blue LED that many boards have. The chip blinks and dims it by itself, so it also works while
//! Wi-Fi blocks everything else.

use esp_hal::{
    gpio::DriveMode,
    ledc::{
        HighSpeed, Ledc,
        channel::{self, Channel, ChannelHW, ChannelIFace},
        timer::{
            self, HSClockSource, Timer, TimerIFace,
            config::{Config, Duty},
        },
    },
    peripherals::{GPIO2, LEDC},
    time::Rate,
};
use static_cell::StaticCell;

/// The highest brightness.
pub const FULL: u8 = u8::MAX;

/// How exactly the LED can be dimmed, in bits.
const DEPTH: Duty = Duty::Duty13Bit;

type Clock = Timer<'static, HighSpeed>;

pub struct Light {
    channel: Channel<'static, HighSpeed>,
    slow: &'static Clock,
    dimmer: &'static Clock,
    is_blinking: bool,
}

impl Light {
    /// Starts to blink quickly.
    pub fn new(ledc: LEDC<'static>, pin: GPIO2<'static>) -> Self {
        static CLOCKS: StaticCell<[Clock; 3]> = StaticCell::new();
        let ledc = Ledc::new(ledc);
        // Only the finest steps make a clock slow enough for blinking.
        let clocks = [
            (timer::Number::Timer0, Duty::Duty20Bit, Rate::from_hz(4)),
            (timer::Number::Timer1, Duty::Duty20Bit, Rate::from_hz(1)),
            (timer::Number::Timer2, DEPTH, Rate::from_khz(5)),
        ];
        let [quick, slow, dimmer] = CLOCKS.init(clocks.map(|(number, duty, frequency)| {
            let mut clock = ledc.timer(number);
            let clock_source = HSClockSource::APBClk;
            let config = Config {
                duty,
                clock_source,
                frequency,
            };
            clock.configure(config).expect("wrong frequency");
            clock
        }));
        let mut light = Self {
            channel: ledc.channel(channel::Number::Channel0, pin),
            slow,
            dimmer,
            is_blinking: true,
        };
        light.follow(quick, 50);
        light
    }

    pub fn blink_slowly(&mut self) {
        self.follow(self.slow, 50);
        self.is_blinking = true;
    }

    /// Shines steadily. Half the brightness also looks like about half.
    pub fn shine(&mut self, brightness: u8) {
        if self.is_blinking {
            self.follow(self.dimmer, 0);
            self.is_blinking = false;
        }
        let square = u32::from(brightness).pow(2);
        let duty = (square << DEPTH as u32).div_ceil(u32::from(FULL).pow(2));
        self.channel.set_duty_hw(duty);
    }

    fn follow(&mut self, timer: &'static Clock, duty_pct: u8) {
        let config = channel::config::Config {
            timer,
            duty_pct,
            drive_mode: DriveMode::PushPull,
        };
        self.channel.configure(config).expect("the clock runs");
    }
}
