//! Tries out the turntable (story T-10).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Result, bail};
use clap::Subcommand;
use turntable::{TiltAngle, TiltSpeed, TurnAngle, TurnSpeed, Turntable};
use turntable_bluetooth::BluetoothLink;

const INTERVAL: Duration = Duration::from_millis(50);

#[derive(Subcommand)]
pub enum TurntableAction {
    /// Show its version and position. Nothing moves
    Info,
    /// Stop all movement, also one that another program started
    Stop,
    /// Turn from where it is, and wait until it is done. Ctrl+C stops it
    Turn {
        /// From -360 to 360. Positive is clockwise, seen from above
        #[arg(allow_negative_numbers = true)]
        degrees: f64,
        #[command(flatten)]
        speed: TurnSpeedArgs,
    },
    /// Turn the shorter way to where it was when switched on
    Back {
        #[command(flatten)]
        speed: TurnSpeedArgs,
    },
    /// Tilt the plate. An object on it can slide off
    Tilt {
        /// From -30 to 30
        #[arg(allow_negative_numbers = true)]
        degrees: f64,
        #[command(flatten)]
        speed: TiltSpeedArgs,
    },
    /// Tilt the plate back to level
    Level {
        #[command(flatten)]
        speed: TiltSpeedArgs,
    },
}

#[derive(clap::Args)]
pub struct TurnSpeedArgs {
    /// From 17.4, the fastest, to 9999
    #[arg(long, default_value_t = 60.0)]
    seconds_per_turn: f64,
}

#[derive(clap::Args)]
pub struct TiltSpeedArgs {
    /// Seconds for 360 degrees of tilting, from 40, the fastest, to 90
    #[arg(long, default_value_t = *TiltSpeed::LIMITS.end())]
    seconds_per_turn: f64,
}

pub fn perform(action: TurntableAction) -> Result<()> {
    // Checked first, because connecting takes a while.
    let start: Box<dyn FnOnce(&mut Turntable<_>) -> _> = match action {
        TurntableAction::Info => return info(),
        TurntableAction::Stop => Box::new(Turntable::stop),
        TurntableAction::Turn { degrees, speed } => {
            let angle = TurnAngle::new(degrees)?;
            let speed = TurnSpeed::new(speed.seconds_per_turn)?;
            Box::new(move |table| table.turn(angle, speed))
        }
        TurntableAction::Back { speed } => {
            let speed = TurnSpeed::new(speed.seconds_per_turn)?;
            Box::new(move |table| table.turn_back(speed))
        }
        TurntableAction::Tilt { degrees, speed } => {
            let angle = TiltAngle::new(degrees)?;
            let speed = TiltSpeed::new(speed.seconds_per_turn)?;
            Box::new(move |table| table.tilt(angle, speed))
        }
        TurntableAction::Level { speed } => {
            let speed = TiltSpeed::new(speed.seconds_per_turn)?;
            Box::new(move |table| table.level(speed))
        }
    };

    // Without this, Ctrl+C would end the program with the table still moving.
    let interrupted = Arc::new(AtomicBool::new(false));
    let flag = interrupted.clone();
    ctrlc::set_handler(move || flag.store(true, Ordering::Relaxed))?;

    let mut table = connect(&|| !interrupted.load(Ordering::Relaxed))?;
    start(&mut table)?;
    while table.is_turning() || table.is_tilting() {
        if interrupted.load(Ordering::Relaxed) {
            // Dropping the table stops it.
            bail!("stopped with Ctrl+C");
        }
        table.update(INTERVAL)?;
    }
    print_position(&table);
    Ok(())
}

fn info() -> Result<()> {
    let table = connect(&|| true)?;
    print_position(&table);
    if table.is_turning() {
        println!("It is turning, started by another program. \"turntable stop\" stops it");
    }
    Ok(())
}

pub fn connect(is_wanted: &dyn Fn() -> bool) -> Result<Turntable<BluetoothLink>> {
    println!("Looking for the turntable...");
    let table = Turntable::new(BluetoothLink::connect(is_wanted)?)?;
    println!("Connected, version {}", table.firmware());
    Ok(table)
}

fn print_position(table: &Turntable<BluetoothLink>) {
    println!(
        "Turned to {:.2} degrees, tilted to {:.1} degrees",
        table.turn_angle(),
        table.tilt_angle()
    );
}
