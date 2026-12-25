//! USB cable on a phone or tablet. Android has no serial ports: its USB service finds the board and asks the user,
//! then the board's serial interface (USB CDC) is spoken directly.

use super::{Port, PortKind, VID_RASPBERRY};
use crate::android::{call, with_app};
use crate::controller::Transport;
use jni::objects::{JObject, JObjectArray, JString, JValue};
use jni::{Env, jni_sig, jni_str};
use nusb::transfer::{Bulk, ControlOut, ControlType, In, Out, Recipient};
use nusb::{Endpoint, Interface, MaybeFuture};
use std::collections::VecDeque;
use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::time::Duration;

/// Interface classes of a USB serial device.
const CDC_CONTROL: u8 = 0x02;
const CDC_DATA: u8 = 0x0A;
/// Reads waiting at the board, so that nothing is held up between two frames of the screen.
const READS: usize = 16;
const READ_SIZE: usize = 512;
/// The board has one second to take what is written, as on a computer.
const WRITE_TIME: Duration = Duration::from_secs(1);

/// Runs `f` with the app and Android's USB service.
fn with_usb<T>(f: impl FnOnce(&mut Env, &JObject, &JObject) -> jni::errors::Result<T>) -> io::Result<T> {
    with_app(|env, app| {
        let name = env.new_string("usb")?;
        let usb = call!(env, app, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &name)?.l()?;
        f(env, app, &usb)
    })
}

/// USB devices with a serial interface. The place in this list is the name of the port ("USB 1"):
/// Android's own name changes every time the cable is plugged in.
fn devices<'a>(env: &mut Env<'a>, usb: &JObject) -> jni::errors::Result<Vec<JObject<'a>>> {
    let map = call!(env, usb, "getDeviceList", "()Ljava/util/HashMap;")?.l()?;
    let values = call!(env, &map, "values", "()Ljava/util/Collection;")?.l()?;
    let all = call!(env, &values, "toArray", "()[Ljava/lang/Object;")?.l()?;
    let all = env.cast_local::<JObjectArray>(all)?;
    let mut found = Vec::new();
    for i in 0..all.len(env)? {
        let device = all.get_element(env, i)?;
        for n in 0..call!(env, &device, "getInterfaceCount", "()I")?.i()? {
            let interface = call!(env, &device, "getInterface", "(I)Landroid/hardware/usb/UsbInterface;", n)?.l()?;
            if call!(env, &interface, "getInterfaceClass", "()I")?.i()? == i32::from(CDC_DATA) {
                found.push(device);
                break;
            }
        }
    }
    Ok(found)
}

fn allowed(env: &mut Env, usb: &JObject, device: &JObject) -> jni::errors::Result<bool> {
    call!(env, usb, "hasPermission", "(Landroid/hardware/usb/UsbDevice;)Z", device)?.z()
}

pub fn list() -> Vec<Port> {
    let ports = with_usb(|env, _, usb| {
        let mut ports = Vec::new();
        for device in devices(env, usb)? {
            let vendor = call!(env, &device, "getVendorId", "()I")?.i()?;
            let product = call!(env, &device, "getProductName", "()Ljava/lang/String;")?.l()?;
            let product = if product.is_null() { None } else { Some(env.cast_local::<JString>(product)?.try_to_string(env)?) };
            ports.push(Port {
                path: format!("USB {}", ports.len() + 1),
                kind: if vendor == i32::from(VID_RASPBERRY) { PortKind::Pico } else { PortKind::Usb },
                product,
                allowed: allowed(env, usb, &device)?,
            });
        }
        Ok(ports)
    });
    ports.unwrap_or_else(|e| {
        log::warn!("USB list: {e}");
        Vec::new()
    })
}

/// Opens the device, or makes Android ask the user for permission (`PermissionDenied`; `Port::allowed` tells when the answer is yes).
fn open_device(path: &str) -> io::Result<OwnedFd> {
    let place = path.strip_prefix("USB ").and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
    with_usb(|env, app, usb| {
        let Some(device) = devices(env, usb)?.into_iter().nth(place.wrapping_sub(1)) else { return Ok(Err(io::ErrorKind::NotFound.into())) };
        if !allowed(env, usb, &device)? {
            // The answer is not awaited here, so what is sent back is of no interest
            let action = env.new_string("com.steelscontrol.sts.USB")?;
            let intent = env.new_object(jni_str!("android/content/Intent"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::from(&action)])?;
            const FLAG_IMMUTABLE: i32 = 0x0400_0000;
            let args = [JValue::from(app), JValue::from(0), JValue::from(&intent), JValue::from(FLAG_IMMUTABLE)];
            let sig = jni_sig!("(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;");
            let answer = env.call_static_method(jni_str!("android/app/PendingIntent"), jni_str!("getBroadcast"), sig, &args)?.l()?;
            call!(env, usb, "requestPermission", "(Landroid/hardware/usb/UsbDevice;Landroid/app/PendingIntent;)V", &device, &answer)?;
            return Ok(Err(io::ErrorKind::PermissionDenied.into()));
        }
        let open = call!(env, usb, "openDevice", "(Landroid/hardware/usb/UsbDevice;)Landroid/hardware/usb/UsbDeviceConnection;", &device)?.l()?;
        if open.is_null() {
            return Ok(Err(io::ErrorKind::ResourceBusy.into()));
        }
        let fd = call!(env, &open, "getFileDescriptor", "()I")?.i()?;
        // Our own copy stays open after Java closes its connection
        let fd = if fd < 0 { Err(io::ErrorKind::NotFound.into()) } else { unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned() };
        call!(env, &open, "close", "()V")?;
        Ok(fd)
    })?
}

pub struct Serial {
    /// Keeps the control interface ours while connected.
    control: Interface,
    input: Endpoint<Bulk, In>,
    output: Endpoint<Bulk, Out>,
    /// Received but not read yet.
    got: VecDeque<u8>,
    name: String,
}

impl Serial {
    pub fn open(path: &str) -> io::Result<Self> {
        let device = nusb::Device::from_fd(open_device(path)?).wait()?;
        let missing = || io::Error::from(io::ErrorKind::Unsupported);
        let (mut control, mut data, mut ends) = (None, None, (None, None));
        for i in device.active_configuration().map_err(io::Error::other)?.interface_alt_settings() {
            match i.class() {
                CDC_CONTROL if control.is_none() => control = Some(i.interface_number()),
                CDC_DATA if data.is_none() => {
                    data = Some(i.interface_number());
                    for e in i.endpoints() {
                        if e.address() & 0x80 != 0 { ends.0 = Some(e.address()) } else { ends.1 = Some(e.address()) }
                    }
                }
                _ => {}
            }
        }
        let control = device.detach_and_claim_interface(control.ok_or_else(missing)?).wait()?;
        let data = device.detach_and_claim_interface(data.ok_or_else(missing)?).wait()?;
        let mut s = Self { control, input: data.endpoint(ends.0.ok_or_else(missing)?)?, output: data.endpoint(ends.1.ok_or_else(missing)?)?, got: VecDeque::new(), name: path.into() };
        // 115200 baud, 8 bits, no parity: of no use over USB, but the board expects to be told
        let mut line = 115_200u32.to_le_bytes().to_vec();
        line.extend([0, 0, 8]);
        s.tell(0x20, 0, &line)?;
        // The board sends no data until DTR is on
        s.tell(0x22, 0b11, &[])?;
        for _ in 0..READS {
            s.input.submit(s.input.allocate(READ_SIZE));
        }
        Ok(s)
    }

    fn tell(&self, request: u8, value: u16, data: &[u8]) -> io::Result<()> {
        let index = self.control.interface_number().into();
        let ask = ControlOut { control_type: ControlType::Class, recipient: Recipient::Interface, request, value, index, data };
        Ok(self.control.control_out(ask, WRITE_TIME).wait()?)
    }
}

impl Drop for Serial {
    /// The board notices that the app has gone, as when a port is closed on a computer.
    fn drop(&mut self) {
        let _ = self.tell(0x22, 0, &[]);
    }
}

impl Transport for Serial {
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        Ok(self.output.transfer_blocking(data.to_vec().into(), WRITE_TIME).status?)
    }
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.got.len() < buf.len()
            && let Some(done) = self.input.wait_next_complete(Duration::ZERO)
        {
            done.status?;
            self.got.extend(&done.buffer[..done.actual_len]);
            self.input.submit(self.input.allocate(READ_SIZE));
        }
        let n = self.got.len().min(buf.len());
        for (to, from) in buf.iter_mut().zip(self.got.drain(..n)) {
            *to = from;
        }
        Ok(n)
    }
    fn name(&self) -> String {
        self.name.clone()
    }
}
