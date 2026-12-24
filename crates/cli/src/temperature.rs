use anyhow::Result;
use device::connect;
use device_api::{CalibrationFiles, CalibrationPart, ReadError, Scanner, Temperatures};

/// Differences above this are worth a warning. A first guess: we have not
/// measured yet how much temperature changes our points.
const WARNING_DIFFERENCE: f64 = 5.0;

pub struct Reading {
    pub now: Temperatures,
    /// The scanner's own files, unchanged. Empty if it has none.
    pub files: CalibrationFiles,
    /// Degrees Celsius.
    pub calibration: Option<f64>,
}

impl Reading {
    pub fn take(scanner: &dyn Scanner) -> Result<Self> {
        let now = scanner.temperatures()?;
        let files = match scanner.read_calibration(&[CalibrationPart::Temperature]) {
            Ok(files) => files,
            // Normal when the scanner was never calibrated by its user.
            Err(ReadError::NotFound(_)) => {
                return Ok(Self {
                    now,
                    files: CalibrationFiles::default(),
                    calibration: None,
                });
            }
            Err(error) => return Err(error.into()),
        };
        Ok(Self {
            now,
            calibration: Some(scanner.model().calibration_temperature(&files)?),
            files,
        })
    }

    pub fn print(&self) {
        let inside = self.now.inside();
        println!("Scanner temperature: {inside:.1} C inside");
        let Some(calibration) = self.calibration else {
            println!("The scanner has no calibration temperature to compare with");
            return;
        };
        let difference = inside - calibration;
        println!("Calibrated at {calibration:.1} C ({difference:+.1} C now)");
        if let Some(advice) = advice(difference) {
            println!("Warning: {advice}");
        }
    }
}

fn advice(difference: f64) -> Option<&'static str> {
    if difference < -WARNING_DIFFERENCE {
        Some("much colder than at calibration; let the scanner warm up for precise work")
    } else if difference > WARNING_DIFFERENCE {
        Some("much warmer than at calibration; let the scanner cool down for precise work")
    } else {
        None
    }
}

pub fn show() -> Result<()> {
    let reading = Reading::take(&*connect()?)?;
    reading.print();
    let sensors: Vec<_> = reading
        .now
        .sensors()
        .iter()
        .map(|t| format!("{t:.1}"))
        .collect();
    println!(
        "Sensors: {} C; processor: {:.1} C",
        sensors.join(", "),
        reading.now.processor
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_only_about_large_differences() {
        assert!(advice(-8.0).unwrap().contains("colder"));
        assert!(advice(8.0).unwrap().contains("warmer"));
        assert_eq!(advice(-4.9), None);
        assert_eq!(advice(4.9), None);
    }
}
