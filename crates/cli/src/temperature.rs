use anyhow::{Context, Result};
use device::{ReadError, ReadableFile, Scanner, Temperatures};

/// Differences above this are worth a warning. A first guess: we have not
/// measured yet how much temperature changes our points.
const WARNING_DIFFERENCE: f64 = 5.0;

pub struct Reading {
    pub now: Temperatures,
    /// The scanner's own file, unchanged.
    pub calibration_file: Option<Vec<u8>>,
    /// Degrees Celsius.
    pub calibration: Option<f64>,
}

impl Reading {
    pub fn take(scanner: &Scanner) -> Result<Self> {
        let now = scanner.temperatures()?;
        let calibration_file = match scanner.read_file(ReadableFile::CalibrationTemperature) {
            Ok(file) => Some(file),
            // Normal when the scanner was never calibrated with Revo Scan.
            Err(ReadError::NotFound(_)) => None,
            Err(error) => return Err(error.into()),
        };
        let calibration = calibration_file.as_deref().map(parse).transpose()?;
        Ok(Self {
            now,
            calibration_file,
            calibration,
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

fn parse(file: &[u8]) -> Result<f64> {
    let json: serde_json::Value =
        serde_json::from_slice(file).context("the calibration temperature file is not JSON")?;
    json["scanner"]
        .as_f64()
        .context("the calibration temperature file has no temperature")
}

pub fn show() -> Result<()> {
    let reading = Reading::take(&Scanner::connect()?)?;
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
    fn reads_the_calibration_temperature() {
        let file = br#"{"date":"2026-01-01 10:00:00","scanner":28.5,"scannerTempRecord":[28.4]}"#;
        assert_eq!(parse(file).unwrap(), 28.5);
        assert!(parse(b"{}").is_err());
        assert!(parse(b"\x01\x02").is_err());
    }

    #[test]
    fn warns_only_about_large_differences() {
        assert!(advice(-8.0).unwrap().contains("colder"));
        assert!(advice(8.0).unwrap().contains("warmer"));
        assert_eq!(advice(-4.9), None);
        assert_eq!(advice(4.9), None);
    }
}
