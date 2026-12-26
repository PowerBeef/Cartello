//! Disposable synthetic guest worker. This binary is never embedded in Cartello.app.
#![allow(dead_code, unused_imports, unused_variables)]
#[cfg(not(cartello_native))]
fn main() {
    panic!("Use macOS/Tests/native_player.py to build this lab target");
}

#[cfg(cartello_native)]
mod cheats;
#[cfg(cartello_native)]
mod device;
#[cfg(cartello_native)]
#[path = "../macOS/Native/player.rs"]
mod native;
#[cfg(cartello_native)]
mod savestates;
#[cfg(cartello_native)]
mod ui;

fn hardcore_enabled() -> bool {
    false
}

#[cfg(cartello_native)]
fn main() -> std::io::Result<()> {
    if std::env::current_exe()?
        .file_name()
        .is_some_and(|s| s == "Machine")
    {
        unsafe extern "C" {
            fn cartello_service() -> i32;
        }
        std::process::exit(unsafe { cartello_service() });
    }
    run(std::env::args().nth(1).unwrap().parse().unwrap(), false)
}

// Only the signed, self-contained service fixture can invoke this entry.
// No IPC payload controls guest files, generated instructions or save paths.
#[cfg(cartello_native)]
#[unsafe(no_mangle)]
extern "C" fn cartello_run_fixture() -> i32 {
    // Dispatch callback threads have a small stack. Device initialization
    // needs the main-thread stack budget of the standalone player.
    std::thread::Builder::new()
        .name("cartello-machine".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(verify_fixture)
        .ok()
        .and_then(|t| t.join().ok())
        .unwrap_or(99)
}

#[cfg(cartello_native)]
fn verify_fixture() -> i32 {
    use sha2::{Digest, Sha256};
    let Some(root) = ui::apple::test_root() else {
        return 96;
    };
    let verify = || -> std::io::Result<bool> {
        run(8, true)?;
        let expected = std::fs::read_to_string(root.join("expected.txt"))?;
        let mut actual = String::new();
        for file in ["behavior.txt", "surface.bin", "filtered.bin"] {
            let bytes = std::fs::read(root.join(file))?;
            for byte in Sha256::digest(bytes) {
                actual += &format!("{byte:02x}");
            }
            actual.push('\n');
        }
        Ok(actual == expected)
    };
    let matched = verify().unwrap_or(false);
    if std::env::set_current_dir(std::env::temp_dir()).is_err() {
        return 97;
    }
    if matched { 0 } else { 98 }
}

#[cfg(cartello_native)]
fn run(mib: u32, require_jit: bool) -> std::io::Result<()> {
    use std::fs;
    let root = ui::apple::test_root().expect("requires a marked, disposable test directory");
    assert_eq!(root, std::env::current_dir()?.canonicalize()?);

    assert!(matches!(mib, 4 | 8));
    if std::env::var_os("CARTELLO_PI_CAPTURE").is_some() {
        device::pi::tests::native_captures(mib);
        device::pi::tests::cartridge_dma_captures_timing();
        println!("PASS native PI 24512 records and 8064 timing deltas");
        return Ok(());
    }
    let rom = fs::read(root.join("test.z64"))?;
    let dirs = ui::get_dirs();
    for dir in [
        &dirs.config_dir,
        &dirs.cache_dir,
        &dirs.data_dir.join("saves"),
        &dirs.data_dir.join("states"),
    ] {
        fs::create_dir_all(dir)?;
    }
    let mut d = device::Device::new(false);
    d.ui.dirs = dirs;
    d.rdram.size = mib << 20;
    d.ui.config.input.controller_enabled = [true, false, false, false];
    d.ui.speed_limiter.enabled = false;
    device::cart::rom::init(&mut d, &rom);
    ui::storage::init(&mut d.ui, &rom)?;
    device::rdram::init(&mut d)?;
    device::init_rng_rtc(&mut d, Some(1));
    d.cart.rtc_timestamp = 1_700_000_000;
    device::mi::init(&mut d);
    device::pif::init(&mut d);
    device::memory::init(&mut d);
    device::cache::init(&mut d);
    device::rsp_interface::init(&mut d);
    device::rdp::init(&mut d);
    device::cpu::init(&mut d);
    device::vi::init(&mut d);
    const BANK: usize = device::controller::mempak::MEMPAK_SIZE;
    let seeded = std::env::var_os("CARTELLO_TEST_PAK").is_some();
    if seeded {
        // Exercise the real loading and resizing path, but only in the
        // marked disposable root. Never accept a user-supplied save path.
        use std::io::Write;
        let seed = root.join("port1.mpk");
        let dest = &d.ui.storage.paths.pak_file_path;
        if std::env::var_os("CARTELLO_TEST_GAME_PROBE").is_none()
            || fs::symlink_metadata(&seed)?.len() != BANK as u64
            || !fs::symlink_metadata(&seed)?.is_file()
            || dest.parent().is_none_or(|p| {
                p != root.join("data/saves") || p.canonicalize().ok().as_deref() != Some(p)
            })
        {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let data = fs::read(seed)?;
        if data.len() != BANK || data[0x3a] != 1 {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        fs::File::create_new(dest)?.write_all(&data)?;
        ui::storage::load_saves(&mut d)?;
        if d.ui.storage.saves.mempak.data != data {
            return Err(std::io::Error::other("disposable Pak load failed"));
        }
    }
    ui::storage::format_saves(&mut d);
    let other_ports = seeded.then(|| d.ui.storage.saves.mempak.data[BANK..].to_vec());
    if std::env::var("CARTELLO_TEST_BOUNDARIES").as_deref() == Ok("1") {
        native::boundaries::run(&mut d);
        return Ok(());
    }
    if root.join("fixture.zip").exists() {
        assert!(savestates::native_load(&mut d, &root.join("fixture.zip")));
        savestates::native_save(&d, &root.join("roundtrip.zip"));
        assert!(savestates::native_load(&mut d, &root.join("roundtrip.zip")));
        return Ok(());
    }
    if std::env::var("CARTELLO_TEST_ISVIEWER").as_deref() == Ok("1") {
        d.native.start_assertions();
        device::cpu::run(&mut d);
        d.native.finish();
        return Ok(());
    }
    d.native.start(&fs::read(root.join("pad.bin"))?)?;
    // Unlike a flashcart, a cold commercial boot needs writable, blank
    // cartridge media. All paths above resolve inside the marked test root.
    if std::env::var_os("CARTELLO_TEST_GAME_PROBE").is_some() {
        d.ui.storage.saves.write_to_disk = true;
    }
    d.ui.video.behavior = Some(ui::video::BehaviorTrace::open().unwrap());
    device::cpu::run(&mut d);
    d.native.finish();
    if std::env::var_os("CARTELLO_TEST_GAME_PROBE").is_some() && !ui::storage::flush_saves(&mut d) {
        return Err(std::io::Error::other(
            "disposable cartridge media write failed",
        ));
    }
    if let Some(others) = other_ports {
        use std::io::Write;
        let expected = d.ui.storage.saves.mempak.data.clone();
        ui::storage::load_saves(&mut d)?;
        ui::storage::format_saves(&mut d);
        if expected.len() != BANK * 4
            || d.ui.storage.saves.mempak.data != expected
            || expected[BANK..] != others
        {
            return Err(std::io::Error::other("disposable Pak round trip failed"));
        }
        fs::File::create_new(root.join("port1-after.mpk"))?.write_all(&expected[..BANK])?;
    }
    if require_jit && !d.native.executed_native() {
        return Err(std::io::Error::other("missing translated blocks"));
    }
    Ok(())
}
