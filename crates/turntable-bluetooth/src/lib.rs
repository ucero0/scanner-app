//! The Bluetooth connection to the turntable, through Windows.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use turntable::{Link, TurntableError};
use windows::Devices::Bluetooth::Advertisement::{
    BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementWatcher,
    BluetoothLEScanningMode,
};
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCharacteristic, GattClientCharacteristicConfigurationDescriptorValue,
    GattCommunicationStatus, GattDeviceService, GattValueChangedEventArgs, GattWriteOption,
};
use windows::Devices::Bluetooth::{
    BluetoothAddressType, BluetoothCacheMode, BluetoothConnectionStatus, BluetoothLEDevice,
};
use windows::Foundation::{IAsyncOperation, TypedEventHandler};
use windows::Storage::Streams::{DataReader, DataWriter};
use windows::core::{GUID, RuntimeType};

const NAME: &str = "REVO_DUAL_AXIS_TABLE";
/// The turntable has another service, probably for firmware updates. This app
/// must never use it.
const SERVICE: GUID = GUID::from_u128(0x0000ffe0_0000_1000_8000_00805f9b34fb);
/// Commands and answers both use this one.
const CHARACTERISTIC: GUID = GUID::from_u128(0x0000ffe1_0000_1000_8000_00805f9b34fb);

const SEARCH_PATIENCE: Duration = Duration::from_secs(15);
const CONNECT_PATIENCE: Duration = Duration::from_secs(20);
const SEND_PATIENCE: Duration = Duration::from_secs(2);
/// How often waiting looks whether it is still wanted.
const CHECK_INTERVAL: Duration = Duration::from_millis(100);

/// An error inside this crate. It takes over those of Windows, which the
/// general [`TurntableError`] must not know.
struct Failure(TurntableError);

impl From<TurntableError> for Failure {
    fn from(error: TurntableError) -> Self {
        Self(error)
    }
}

impl From<windows::core::Error> for Failure {
    fn from(error: windows::core::Error) -> Self {
        Self(TurntableError::System(error.to_string()))
    }
}

enum Event {
    Data(Vec<u8>),
    Disconnected,
}

/// Dropping it disconnects.
pub struct BluetoothLink {
    device: BluetoothLEDevice,
    service: GattDeviceService,
    characteristic: GattCharacteristic,
    events: Receiver<Event>,
}

impl BluetoothLink {
    /// Finds the turntable by its name and connects. Gives up early once
    /// `is_wanted` returns `false`.
    pub fn connect(is_wanted: &dyn Fn() -> bool) -> Result<Self, TurntableError> {
        Self::find_and_open(is_wanted).map_err(|failure| failure.0)
    }

    fn find_and_open(is_wanted: &dyn Fn() -> bool) -> Result<Self, Failure> {
        let (address, kind) = find(is_wanted)?;
        let wait = Wait {
            deadline: Instant::now() + CONNECT_PATIENCE,
            is_wanted,
        };
        let device = wait.for_result(
            BluetoothLEDevice::FromBluetoothAddressWithBluetoothAddressTypeAsync(address, kind)?,
        )?;
        match open(&device, &wait) {
            Ok((service, characteristic, events)) => Ok(Self {
                device,
                service,
                characteristic,
                events,
            }),
            Err(error) => {
                // Otherwise Windows may keep a half-open connection.
                _ = device.Close();
                Err(error)
            }
        }
    }

    fn write(&self, message: &str) -> Result<(), Failure> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(message.as_bytes())?;
        let option = GattWriteOption::WriteWithoutResponse;
        let sending = self
            .characteristic
            .WriteValueWithOptionAsync(&writer.DetachBuffer()?, option)?;
        let wait = Wait {
            deadline: Instant::now() + SEND_PATIENCE,
            is_wanted: &|| true,
        };
        Ok(check(wait.for_result(sending)?)?)
    }
}

impl Link for BluetoothLink {
    fn send(&mut self, message: &str) -> Result<(), TurntableError> {
        self.write(message).map_err(|failure| failure.0)
    }

    fn receive(&mut self, patience: Duration) -> Result<Option<Vec<u8>>, TurntableError> {
        match self.events.recv_timeout(patience) {
            Ok(Event::Data(data)) => Ok(Some(data)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Ok(Event::Disconnected) | Err(RecvTimeoutError::Disconnected) => {
                Err(TurntableError::Lost)
            }
        }
    }
}

impl Drop for BluetoothLink {
    fn drop(&mut self) {
        // Nothing more can be done if Windows refuses to close them.
        _ = self.service.Close();
        _ = self.device.Close();
    }
}

fn find(is_wanted: &dyn Fn() -> bool) -> Result<(u64, BluetoothAddressType), Failure> {
    let watcher = BluetoothLEAdvertisementWatcher::new()?;
    // The name may come only when asked for.
    watcher.SetScanningMode(BluetoothLEScanningMode::Active)?;
    let (sender, found) = channel();
    watcher.Received(&TypedEventHandler::new(
        move |_, args: windows::core::Ref<BluetoothLEAdvertisementReceivedEventArgs>| {
            let args = args.ok()?;
            if args.Advertisement()?.LocalName()? == NAME {
                // Later ones are not needed any more.
                _ = sender.send((args.BluetoothAddress()?, args.BluetoothAddressType()?));
            }
            Ok(())
        },
    ))?;
    watcher.Start()?;
    let wait = Wait {
        deadline: Instant::now() + SEARCH_PATIENCE,
        is_wanted,
    };
    let result = wait.for_message(&found);
    watcher.Stop()?;
    Ok(result?.ok_or(TurntableError::NotFound)?)
}

type Opened = (GattDeviceService, GattCharacteristic, Receiver<Event>);

fn open(device: &BluetoothLEDevice, wait: &Wait) -> Result<Opened, Failure> {
    let fresh = BluetoothCacheMode::Uncached;
    let services =
        wait.for_result(device.GetGattServicesForUuidWithCacheModeAsync(SERVICE, fresh)?)?;
    check(services.Status()?)?;
    let service = first(services.Services()?)?;
    let characteristics = wait
        .for_result(service.GetCharacteristicsForUuidWithCacheModeAsync(CHARACTERISTIC, fresh)?)?;
    check(characteristics.Status()?)?;
    let characteristic: GattCharacteristic = first(characteristics.Characteristics()?)?;

    let (sender, events) = channel();
    characteristic.ValueChanged(&on_data(sender.clone()))?;
    device.ConnectionStatusChanged(&on_status(sender))?;
    let notify = GattClientCharacteristicConfigurationDescriptorValue::Notify;
    let answers = characteristic.WriteClientCharacteristicConfigurationDescriptorAsync(notify)?;
    check(wait.for_result(answers)?)?;
    Ok((service, characteristic, events))
}

fn first<T: RuntimeType>(
    found: windows::Foundation::Collections::IVectorView<T>,
) -> Result<T, Failure> {
    if found.Size()? == 0 {
        return Err(TurntableError::Unexpected(
            "it does not offer the known Bluetooth service".to_owned(),
        )
        .into());
    }
    Ok(found.GetAt(0)?)
}

fn on_data(
    sender: Sender<Event>,
) -> TypedEventHandler<GattCharacteristic, GattValueChangedEventArgs> {
    TypedEventHandler::new(
        move |_, args: windows::core::Ref<GattValueChangedEventArgs>| {
            let reader = DataReader::FromBuffer(&args.ok()?.CharacteristicValue()?)?;
            let mut data = vec![0; reader.UnconsumedBufferLength()? as usize];
            reader.ReadBytes(&mut data)?;
            // Nobody listens any more while disconnecting.
            _ = sender.send(Event::Data(data));
            Ok(())
        },
    )
}

fn on_status(
    sender: Sender<Event>,
) -> TypedEventHandler<BluetoothLEDevice, windows::core::IInspectable> {
    TypedEventHandler::new(move |device: windows::core::Ref<BluetoothLEDevice>, _| {
        if device.ok()?.ConnectionStatus()? == BluetoothConnectionStatus::Disconnected {
            _ = sender.send(Event::Disconnected);
        }
        Ok(())
    })
}

fn check(status: GattCommunicationStatus) -> Result<(), TurntableError> {
    match status {
        GattCommunicationStatus::Success => Ok(()),
        GattCommunicationStatus::Unreachable => Err(TurntableError::Lost),
        _ => Err(TurntableError::Unexpected(
            "it refused Bluetooth access".to_owned(),
        )),
    }
}

/// Waits for Windows without blocking forever.
struct Wait<'a> {
    deadline: Instant,
    is_wanted: &'a dyn Fn() -> bool,
}

impl Wait<'_> {
    fn for_result<T: RuntimeType + Send + 'static>(
        &self,
        operation: IAsyncOperation<T>,
    ) -> Result<T, Failure> {
        let (sender, results) = channel();
        operation.when(move |result| {
            // Nobody waits for it any more after the deadline.
            _ = sender.send(result);
        })?;
        Ok(self.for_message(&results)?.ok_or(TurntableError::Lost)??)
    }

    /// `None` when the time is over.
    fn for_message<T>(&self, messages: &Receiver<T>) -> Result<Option<T>, TurntableError> {
        while Instant::now() < self.deadline {
            if !(self.is_wanted)() {
                return Err(TurntableError::Cancelled);
            }
            match messages.recv_timeout(CHECK_INTERVAL) {
                Ok(message) => return Ok(Some(message)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(None),
            }
        }
        Ok(None)
    }
}
