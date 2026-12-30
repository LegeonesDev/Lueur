# Contributing / Participer

English or French, both are fine. / En anglais ou en français, au choix.

## Reporting a problem / Signaler un problème

Open an issue with your Lueur version, the exact device model and, if useful, `%APPDATA%\Lueur\journal.txt` (read it first: it shows when the PC was on, locked or idle). Report security problems privately, from the Security tab.

Ouvre un ticket avec ta version de Lueur, le modèle exact de l'appareil et, si c'est utile, `%APPDATA%\Lueur\journal.txt` (relis-le avant : il montre quand le PC était allumé, verrouillé ou inactif). Une faille de sécurité se signale en privé, depuis l'onglet Security.

## Adding a device / Ajouter un appareil

1. One file in `src/devices/`, registered in `DRIVERS`, limited to the **exact** USB or PCI identifiers you tested.
2. Say where the protocol comes from. The source must have a GPL-compatible licence, or be your own work.
3. Test it on the real device and say so in the pull request. Untested drivers are not merged.
4. `cargo test` must pass.

## Rules that protect hardware / Règles qui protègent le matériel

Pull requests that break one of these are refused:

- never write to a device's flash memory, nor to the SPD of memory modules (0x30-0x37, 0x50-0x57);
- never drive a header that can power a pump, and only on motherboards listed in `superio::BOARDS`;
- case fans stay at 30 % or more, and every radiator curve goes through `cooling::sanitize`;
- fans go back to the BIOS when Lueur closes.

The full list is in [docs/developpement.md](docs/developpement.md).
