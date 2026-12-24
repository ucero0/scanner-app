//! The supported scanners. A new one needs its own folder beside this file and
//! one line in [`MODELS`]; `docs/ADDING_A_SCANNER.md` has the steps.

use device_api::{ConnectError, FoundScanner, Model, Scanner};

use crate::metroy_ultra::MetroYUltra;
use crate::usb::{UsbDevice, list_devices};

/// Every supported model.
pub static MODELS: &[Model] = &[&MetroYUltra];

/// The model to assume while no scanner is connected.
pub fn default_model() -> Model {
    &MetroYUltra
}

/// The model that a recording names. Recordings without a name are older than
/// this list, and all came from a MetroY Ultra.
pub fn recorded_model(id: Option<&str>) -> Option<Model> {
    let Some(id) = id else {
        return Some(&MetroYUltra);
    };
    MODELS.iter().copied().find(|model| model.id() == id)
}

/// Lists connected scanners without sending them any command.
pub fn find_scanners() -> Result<Vec<FoundScanner>, ConnectError> {
    Ok(recognise(MODELS, list_devices()?))
}

/// The model of the first connected scanner. Sends no command.
pub fn connected_model() -> Result<Model, ConnectError> {
    first(find_scanners()?).map(|found| found.model)
}

/// Connects to the first scanner found, whatever its model.
pub fn connect() -> Result<Box<dyn Scanner>, ConnectError> {
    let found = first(find_scanners()?)?;
    found.model.open(&found)
}

/// Connects to the first scanner of this model.
pub fn connect_to(model: Model) -> Result<Box<dyn Scanner>, ConnectError> {
    let found = find_scanners()?;
    let mine = found.iter().find(|f| f.model.id() == model.id());
    let not_connected = || ConnectError::NotConnected(model.name().to_owned());
    model.open(mine.ok_or_else(not_connected)?)
}

/// Tells which scanners were looked for.
pub fn not_connected() -> ConnectError {
    let names: Vec<_> = MODELS.iter().map(|m| m.name()).collect();
    ConnectError::NotConnected(names.join(" or "))
}

fn first(found: Vec<FoundScanner>) -> Result<FoundScanner, ConnectError> {
    found.into_iter().next().ok_or_else(not_connected)
}

fn recognise(models: &[Model], devices: impl IntoIterator<Item = UsbDevice>) -> Vec<FoundScanner> {
    let recognise = |device: UsbDevice| {
        let model = models.iter().copied().find(|m| m.usb_id() == device.id)?;
        Some(FoundScanner {
            model,
            serial: device.serial,
            path: device.path,
        })
    };
    devices.into_iter().filter_map(recognise).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use device_api::UsbId;

    use super::*;

    fn device(id: UsbId, serial: &str) -> UsbDevice {
        UsbDevice {
            id,
            serial: serial.into(),
            path: c"test".into(),
        }
    }

    #[test]
    fn no_two_models_can_be_confused() {
        let ids: HashSet<_> = MODELS.iter().map(|m| m.id()).collect();
        let usb_ids: HashSet<_> = MODELS.iter().map(|m| m.usb_id()).collect();
        assert_eq!((ids.len(), usb_ids.len()), (MODELS.len(), MODELS.len()));
    }

    #[test]
    fn a_connected_scanner_gets_its_model() {
        for &model in MODELS {
            let id = model.usb_id();
            let mouse = UsbId {
                product: id.product ^ 1,
                ..id
            };
            let devices = [device(mouse, "mouse"), device(id, "A"), device(id, "B")];
            let found = recognise(MODELS, devices);
            let serials: Vec<_> = found.iter().map(|f| &f.serial).collect();
            assert_eq!(serials, ["A", "B"]);
            assert!(found.iter().all(|f| f.model.id() == model.id()));
        }
    }

    #[test]
    fn without_a_scanner_the_user_reads_what_is_supported() {
        let error = first(recognise(MODELS, [])).err().unwrap().to_string();
        assert!(MODELS.iter().all(|m| error.contains(m.name())), "{error}");
    }

    #[test]
    fn recordings_find_their_model_again() {
        for model in MODELS {
            assert_eq!(recorded_model(Some(model.id())).unwrap().id(), model.id());
        }
        assert_eq!(recorded_model(None).unwrap().id(), "metroy-ultra");
        assert!(recorded_model(Some("unknown")).is_none());
    }
}
