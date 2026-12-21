/// What the scanner can plausibly report, in thousandths of a degree Celsius.
const PLAUSIBLE: std::ops::RangeInclusive<i32> = -40_000..=125_000;

/// Temperatures of the scanner in degrees Celsius.
#[derive(Debug, Clone, PartialEq)]
pub struct Temperatures {
    /// Much hotter than the rest, so it says little about the cameras.
    pub processor: f64,
    /// Never empty.
    sensors: Vec<f64>,
}

impl Temperatures {
    /// Takes the processor first, then the sensors, as the scanner sends them.
    pub(crate) fn new(values: &[i32]) -> Option<Self> {
        if !values.iter().all(|v| PLAUSIBLE.contains(v)) {
            return None;
        }
        let degrees = |&v: &i32| f64::from(v) / 1000.0;
        let (processor, sensors) = values.split_first()?;
        (!sensors.is_empty()).then(|| Self {
            processor: degrees(processor),
            sensors: sensors.iter().map(degrees).collect(),
        })
    }

    pub fn sensors(&self) -> &[f64] {
        &self.sensors
    }

    /// Average of the sensors. Revo Scan stores this same value when it
    /// calibrates, so the two can be compared.
    pub fn inside(&self) -> f64 {
        self.sensors.iter().sum::<f64>() / self.sensors.len() as f64
    }
}
