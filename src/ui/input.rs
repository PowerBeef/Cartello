use crate::ui;
use sdl3_sys::scancode::*;

#[derive(Default, PartialEq, Copy, Clone, serde::Serialize, serde::Deserialize)]
pub struct InputData {
    pub data: u32,
    pub pak_change_pressed: bool,
}

pub fn set_rumble(
    ui: &ui::Ui,
    channel: usize,
    rumble: u8,
    #[cfg(feature = "netplay")] netplay: Option<&crate::netplay::Netplay>,
) {
    #[cfg(feature = "netplay")]
    let channel = match netplay {
        Some(n) if n.player_number != channel => return,
        Some(_) => 0,
        None => channel,
    };
    if let Some(apple) = ui.apple {
        (apple.rumble)(channel as u32, u32::from(rumble & 1));
    }
}

fn handle_hotkeys(keys: u32, last_key_state: u32) {
    let mut event: sdl3_sys::events::SDL_Event = Default::default();
    event.user.r#type = u32::from(sdl3_sys::events::SDL_EVENT_USER);
    if keys & (1 << ui::input_profile::L_TRIG) != 0
        && last_key_state & (1 << ui::input_profile::L_TRIG) == 0
    {
        event.user.code = 1; //save state
        unsafe { sdl3_sys::events::SDL_PushEvent(&mut event) };
    }
    if keys & (1 << ui::input_profile::R_TRIG) != 0
        && last_key_state & (1 << ui::input_profile::R_TRIG) == 0
    {
        event.user.code = 2; //load state
        unsafe { sdl3_sys::events::SDL_PushEvent(&mut event) };
    }
    if keys & (1 << ui::input_profile::START_BUTTON) != 0
        && last_key_state & (1 << ui::input_profile::START_BUTTON) == 0
    {
        event.user.code = 3; //exit game
        unsafe { sdl3_sys::events::SDL_PushEvent(&mut event) };
    }
    if keys & (1 << ui::input_profile::Z_TRIG) != 0
        && last_key_state & (1 << ui::input_profile::Z_TRIG) == 0
    {
        event.user.code = 4; //fast forward
        unsafe { sdl3_sys::events::SDL_PushEvent(&mut event) };
    }
    if keys & (1 << ui::input_profile::L_CBUTTON) != 0
        && last_key_state & (1 << ui::input_profile::L_CBUTTON) == 0
    {
        event.user.code = 5; //load rewind
        unsafe { sdl3_sys::events::SDL_PushEvent(&mut event) };
    }
}

pub fn get(ui: &mut ui::Ui, channel: usize) -> InputData {
    let Some(apple) = ui.apple else {
        return InputData::default();
    };
    let pad = (apple.read_pad)(channel as u32);
    let previous = std::mem::replace(&mut ui.input.previous_pads[channel], pad);
    if pad & 0x8000 != 0 {
        handle_hotkeys(pad, previous);
        return InputData {
            data: 0,
            pak_change_pressed: pad & !previous & (1 << ui::input_profile::B_BUTTON) != 0,
        };
    }
    if channel != 0 || ui::apple::test_root().is_some() {
        return InputData {
            data: pad,
            pak_change_pressed: false,
        };
    }
    // SDL owns this buffer for the lifetime of the video subsystem.
    let keyboard = ui.input.keyboard_state;
    merge_keyboard(pad, |key| unsafe { *keyboard.add(i32::from(key) as usize) })
}

fn merge_keyboard(pad: u32, pressed: impl Fn(SDL_Scancode) -> bool) -> InputData {
    use ui::input_profile::*;
    let mut data = pad;
    if !pressed(SDL_SCANCODE_LALT) && !pressed(SDL_SCANCODE_RALT) {
        for (button, key) in [
            (R_DPAD, SDL_SCANCODE_D),
            (L_DPAD, SDL_SCANCODE_A),
            (D_DPAD, SDL_SCANCODE_S),
            (U_DPAD, SDL_SCANCODE_W),
            (START_BUTTON, SDL_SCANCODE_RETURN),
            (Z_TRIG, SDL_SCANCODE_Z),
            (B_BUTTON, SDL_SCANCODE_LCTRL),
            (A_BUTTON, SDL_SCANCODE_LSHIFT),
            (R_CBUTTON, SDL_SCANCODE_L),
            (L_CBUTTON, SDL_SCANCODE_J),
            (D_CBUTTON, SDL_SCANCODE_K),
            (U_CBUTTON, SDL_SCANCODE_I),
            (R_TRIG, SDL_SCANCODE_C),
            (L_TRIG, SDL_SCANCODE_X),
        ] {
            if pressed(key) {
                data |= 1 << button;
            }
        }
    }
    // Keyboard axes replace both signed stick bytes. The former radial
    // clamp yielded 70 on each diagonal and 85 for a single axis.
    let axis = |minus, plus| {
        if pressed(plus) {
            1i8
        } else if pressed(minus) {
            -1
        } else {
            0
        }
    };
    let x = axis(SDL_SCANCODE_LEFT, SDL_SCANCODE_RIGHT);
    let y = axis(SDL_SCANCODE_DOWN, SDL_SCANCODE_UP);
    if x != 0 || y != 0 {
        let magnitude = if x != 0 && y != 0 { 70 } else { 85 };
        data = (data & 0xffff)
            | ((x * magnitude) as u8 as u32) << 16
            | ((y * magnitude) as u8 as u32) << 24;
    }
    InputData {
        data,
        pak_change_pressed: pressed(SDL_SCANCODE_COMMA),
    }
}

pub fn init(ui: &mut ui::Ui) {
    ui.input.keyboard_state =
        unsafe { sdl3_sys::keyboard::SDL_GetKeyboardState(std::ptr::null_mut()) };
    assert!(!ui.input.keyboard_state.is_null());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_and_controller_share_player_one() {
        let pad = 0x1234_0040;
        assert_eq!(
            merge_keyboard(pad, |k| k == SDL_SCANCODE_LSHIFT).data,
            0x1234_00c0
        );
        assert_eq!(
            merge_keyboard(pad, |k| k == SDL_SCANCODE_LEFT).data,
            0x00ab_0040
        );
        let keys = [SDL_SCANCODE_RIGHT, SDL_SCANCODE_DOWN, SDL_SCANCODE_COMMA];
        let combined = merge_keyboard(pad, |k| keys.contains(&k));
        assert_eq!(combined.data, 0xba46_0040);
        assert!(combined.pak_change_pressed);
    }
}
