---
name: nes
description: Control the built-in pure-Rust NES/Famicom retro console (load demo or local .nes/.zip cartridge, toggle NTSC CRT filter, save/load states, or join as 2P AI co-op player).
---

# NES Retro Console (`nes__*`)

- Use `nes__status` to inspect loaded cartridge, frame count, and connected 1P/2P peers (including mobile WebSocket controllers at `/agent/nes/pad`).
- Use `nes__load_demo` to boot the built-in 2-player 6502 demo cartridge, or `nes__load_rom` to load a user's local `.nes` / `.zip` file.
- Use `nes__press` to act as a 1P or 2P co-op player (`buttons: ["right", "a"], player: 2, frames: 18`).
- Use `nes__save_state` (`op: "save" | "load"`, `slot: 0..3`) for instant save states, and `nes__set_options` for pause/reset/mute/CRT filter/speed.
