# Lueur

[Français](LISEZMOI.md) · **[Download](https://lueur.legeones.fr)**

Lueur controls RGB lighting **and** cooling on a Windows PC, in one small native app (Rust + [Slint](https://slint.dev)). No account, no subscription, no tracking.

![The cooling page](site/public/images/en-refroidissement.webp)

- **Profiles** change lights, fans and pump together: from the tray, a shortcut, the command line, a schedule, or when a game starts.
- **Cooling**: ready-made or hand-drawn curves, or a target temperature that Lueur holds with the slowest possible fan speed.
- **Alerts** when the pump or a fan stops, when the liquid gets too hot, and when the PC runs hotter than it used to at the same load.
- **Keyboard zones**: a colour per key or group, the rest off, and an option to light only the keyboard at night.
- **Game summaries**: what limits each game, what it uses and how hot it got, without opening or modifying the game. A small view can stay on another screen.
- **Airflow** view of the case, with advice when a fan works against the others.

The interface is in English or French, following Windows or your choice in Settings.

## Supported hardware

Lueur drives only these exact models by itself:

| Device | What |
|---|---|
| Corsair H115i RGB Platinum | lights, pump, fans |
| Corsair Lighting Node CORE | up to six QL fans |
| MSI MPG X570 Gaming Pro Carbon WiFi | lights, case fans (SYS_FAN1 to 4) |
| MSI RTX 3080 Gaming X Trio | lights, temperature |
| G.Skill Trident Z RGB | lights, on AMD platforms, through [PawnIO](https://pawnio.eu) |
| Logitech G502 X Plus | lights, battery, DPI per profile |
| Keychron V6 Ultra 8K | lights with a colour per key, over USB |

Devices that support Windows Dynamic Lighting (HID LampArray) can be turned on in the Devices page. This is experimental: it follows the standard but has not been tried on real hardware yet, so reports are welcome.

Lights of many other devices work through [OpenRGB](https://openrgb.org), as an option in the Devices page.

## Safety

Lueur changes fan speeds and talks to hardware buses. It never writes to device flash memory or to the SPD of memory modules, keeps case fans at 30 % or more, forces everything to full speed when the liquid reaches 55 °C, and gives the fans back to the BIOS when it closes. The software comes **without any warranty** (see the licence).

## Privacy

Lueur looks for updates once a day on lueur.legeones.fr (this can be turned off). If you accept it, it also reports the model of devices it does not support yet, shown to you beforehand. Nothing else leaves the PC. No serial number, no user name, and the site keeps no IP address.

## Build

```
cargo test
cargo build --release
```

You need Rust on Windows (MSVC). French texts are in the source; their English version is in `lang/en/LC_MESSAGES/lueur.po` and next to them in the Rust code (`t!("…", "…")`). Everything else is in [docs/developpement.md](docs/developpement.md) (in French) and [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence and credits

GPL-3.0-or-later. Device protocols come from [OpenRGB](https://openrgb.org) and [liquidctl](https://github.com/liquidctl/liquidctl), a temperature register from LibreHardwareMonitor, and the `.bin` files in `assets` from PawnIO.Modules 0.2.12 (LGPL-2.1). Not affiliated with any of the brands named here.
