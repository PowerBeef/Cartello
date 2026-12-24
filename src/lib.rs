#![deny(warnings)]

mod cheats;
mod device;
#[cfg(feature = "netplay")]
mod netplay;
#[cfg(feature = "achievements")]
mod retroachievements;
mod savestates;
mod ui;

fn hardcore_enabled() -> bool {
    #[cfg(feature = "achievements")]
    return retroachievements::get_hardcore();
    #[cfg(not(feature = "achievements"))]
    false
}

/// One synchronous session per Swift player. The public core needs no network runtime.
fn run(path: &std::path::Path, session: ui::apple::Session) -> std::io::Result<()> {
    let dirs = ui::get_dirs();
    for directory in [
        &dirs.config_dir,
        &dirs.cache_dir,
        &dirs.data_dir.join("saves"),
        &dirs.data_dir.join("states"),
    ] {
        std::fs::create_dir_all(directory)?;
    }
    let rom_contents = device::get_rom_contents(path).ok_or_else(|| {
        std::io::Error::other(format!("Could not read ROM file: {}", path.display()))
    })?;
    let mut device = device::Device::new(true);
    #[cfg(feature = "netplay")]
    let mut netplay_config = session.settings.netplay.clone();
    #[cfg(feature = "netplay")]
    if let Some(config) = &mut netplay_config {
        if !(2..=4).contains(&config.number_of_players)
            || config.player_number >= config.number_of_players
            || config.server_addr.is_empty()
            || session.settings.bk2_input_log.is_some()
        {
            return Err(std::io::Error::other("Invalid netplay session"));
        }
        config.ice_config_path = dirs.cache_dir.join("ice_config.json");
    }
    #[cfg(feature = "netplay")]
    let online = netplay_config.is_some();
    #[cfg(not(feature = "netplay"))]
    let online = false;
    device.bk2_playback = session
        .settings
        .bk2_input_log
        .as_deref()
        .map(device::controller::bk2::Playback::open)
        .transpose()?;
    let slot = session.settings.load_state;
    if slot.is_some_and(|n| n > 9 || online || device.bk2_playback.is_some()) {
        return Err(std::io::Error::other("Invalid save slot"));
    }
    session.configure(&mut device.ui);
    let test = ui::apple::test_root().is_some();
    let settings = ui::GameSettings {
        overclock: device.ui.config.emulation.overclock,
        disable_expansion_pak: if test {
            std::env::var_os("CARTELLO_TEST_4MB").is_some()
        } else {
            device.ui.config.emulation.disable_expansion_pak
        },
        load_savestate_slot: slot,
        rng_seed: test.then_some(64),
    };
    if !online {
        for i in 0..4 {
            if device.ui.config.input.transfer_pak[i]
                && !device.ui.config.input.gb_rom_path[i].is_empty()
                && !device.ui.config.input.gb_ram_path[i].is_empty()
                && let Some(rom) =
                    device::controller::gbcart::read_file(&device.ui.config.input.gb_rom_path[i])
                && let Some(ram) =
                    device::controller::gbcart::read_file(&device.ui.config.input.gb_ram_path[i])
            {
                device::controller::gbcart::init(&mut device.transferpaks[i].cart, &rom, &ram);
            }
        }
    }

    #[cfg(any(feature = "netplay", feature = "achievements", feature = "dev-usb"))]
    let runtime = tokio::runtime::Runtime::new()?;
    #[cfg(any(feature = "netplay", feature = "achievements", feature = "dev-usb"))]
    let _guard = runtime.enter();
    #[cfg(feature = "dev-usb")]
    let usb = (!online && device.ui.config.emulation.usb).then(|| {
        let (tx, handle, usb) = ui::usb::init();
        device.ui.usb = usb;
        (tx, handle)
    });
    #[cfg(feature = "achievements")]
    let ra_config =
        retroachievements::start(&dirs.config_dir, !online && device.bk2_playback.is_none());

    ui::sdl_hints();
    let game_result = device::run_game(
        &mut device,
        &rom_contents,
        settings,
        #[cfg(feature = "achievements")]
        ra_config,
        #[cfg(feature = "netplay")]
        netplay_config,
    );
    #[cfg(feature = "achievements")]
    retroachievements::shutdown_client();
    if game_result.is_ok() && !online {
        for i in 0..4 {
            if device.ui.config.input.transfer_pak[i]
                && !device.ui.config.input.gb_ram_path[i].is_empty()
                && !device.transferpaks[i].cart.ram.is_empty()
            {
                device::controller::gbcart::save(
                    &mut device.transferpaks[i].cart,
                    device.vi.elapsed_time as i64,
                    &device.ui.config.input.gb_ram_path[i],
                );
            }
        }
    }

    #[cfg(feature = "dev-usb")]
    if let Some((tx, handle)) = usb {
        ui::usb::close(tx, handle);
    }
    ui::sdl_close();
    game_result
}
