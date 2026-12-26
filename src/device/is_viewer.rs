use crate::device;

const IS_VIEWER_MASK: usize = 0xFFFF;

pub fn read_mem(
    device: &mut device::Device,
    address: u64,
    _access_size: device::memory::AccessSize,
) -> u32 {
    let masked_address = address as usize & IS_VIEWER_MASK;
    u32::from_be_bytes(
        device.cart.is_viewer_buffer[masked_address..masked_address + 4]
            .try_into()
            .unwrap(),
    )
}

pub fn write_mem(device: &mut device::Device, address: u64, value: u32, mask: u32) {
    let masked_address = address as usize & IS_VIEWER_MASK;
    if masked_address == 0x14 {
        let length = (value & mask) as usize;
        if let Some(bytes) = device.cart.is_viewer_buffer.get(0x20..0x20 + length) {
            output(bytes);
            #[cfg(cartello_native)]
            if device.native.end_of_assertions(bytes) {
                device.cpu.running = false;
            }
        }
    } else {
        let mut data = u32::from_be_bytes(
            device.cart.is_viewer_buffer[masked_address..masked_address + 4]
                .try_into()
                .unwrap(),
        );
        device::memory::masked_write_32(&mut data, value, mask);
        device.cart.is_viewer_buffer[masked_address..masked_address + 4]
            .copy_from_slice(&data.to_be_bytes());
    }
}

// A disposable test player runs one cartridge. Keep fragmented guest text
// separate from CARTELLO_V1, without adding fields to serialized devices.
fn output(bytes: &[u8]) {
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};
    static LOG: OnceLock<Option<Mutex<(std::fs::File, usize)>>> = OnceLock::new();
    let sink = LOG.get_or_init(|| {
        let root = crate::ui::apple::test_root()?;
        if std::env::var("CARTELLO_TEST_ISVIEWER").as_deref() != Ok("1") {
            return None;
        }
        let file = std::fs::File::create_new(root.join("isviewer.txt")).ok()?;
        Some(Mutex::new((file, 8 * 1024 * 1024)))
    });
    if let Some(log) = sink {
        let mut guard = log.lock().unwrap();
        let (file, remaining) = &mut *guard;
        if bytes.len() <= *remaining && file.write_all(bytes).is_ok() {
            *remaining -= bytes.len();
        } else {
            *remaining = 0;
        }
    } else if let Ok(data) = std::str::from_utf8(bytes) {
        print!("{data}");
    }
}
