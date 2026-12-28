<p align="center"><img src="rust/window/assets/kotsu.svg" width="96" alt=""></p>

<h1 align="center">Kotsu</h1>

<p align="center">Personal finance in one window: offline, fast and only yours.<br>
<sub>Windows · Linux · Rust · SQLite · MIT</sub></p>

<p align="center"><img src="docs/images/window.png" width="900" alt="The Kotsu window with sample data: months, balance, balance by day, entries and the quick line"></p>

**Kotsu** (コツコツ, *kotsukotsu*) is a Japanese word for "little by little, steadily". It is a desktop app for everyday finances: income, expenses and the month's installments in a single window. You jot an entry on one line, see the whole month and get on with your day.

It works offline and keeps everything in a SQLite file on your computer. No account, no cloud, no telemetry, no ads.

## What it does

- **Quick line:** `89,90 groceries #food @nubank` and Enter. No forms: the amount comes first, then account, category and date in any order.
- **One screen:** balance, income and expenses of the month, balance by day, accounts, spending by category and the list of entries.
- **Installments:** `120 fridge @nubank 10x` becomes 10 installments, one per month.
- **Every month:** entries in categories such as rent, internet or salary show up on their own.
- **Keyboard and mouse:** everything has a key, and the footer reminds you which.
- **Private:** Kotsu never sends anything over the network.

## Install

Only 64-bit PCs. No administrator needed.

**Windows** (PowerShell):

```powershell
irm https://raw.githubusercontent.com/Sera-DAI/kotsu/main/install.ps1 | iex
```

**Linux** (glibc 2.28 or newer: Debian 10, Ubuntu 20.04 and later):

```bash
curl -fsSL https://raw.githubusercontent.com/Sera-DAI/kotsu/main/install.sh | sh
```

Then open **Kotsu** from the menu. To update, close Kotsu and run the same command again. The scripts download the program from the [Releases](https://github.com/Sera-DAI/kotsu/releases) page and check it against `SHA256SUMS`. The programs are not signed, so Windows or an antivirus may show a warning; if you prefer, [build it yourself](#development).

To remove it (your data stays):

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/Sera-DAI/kotsu/main/install.ps1))) -Remove
```

```bash
curl -fsSL https://raw.githubusercontent.com/Sera-DAI/kotsu/main/install.sh | sh -s -- --remove
```

To look around first, `kotsu --sample` opens it with made-up data and saves nothing. The program is `%LOCALAPPDATA%\Programs\Kotsu\kotsu.exe` on Windows and `~/.local/bin/kotsu` on Linux.

## Use

| Key | Action |
|---|---|
| `l` | opens the quick line to log an entry (Enter saves, Esc closes) |
| ← / → | previous / next month |
| ↑ / ↓ | selects an entry (or click it) |
| `/` | filters by `@account`, `#category`, both, or just a name (Esc removes it) |
| `e` | edits the selected entry in the quick line, date included |
| `c` | copies the selected entry into the quick line, dated today |
| `d` | deletes the selected entry |
| `r` | renames the selected entry |
| `m` | turns "every month" on or off for the selected entry's category |
| `x` | data between devices: export, import or compare |
| `b` | makes a backup |
| `v` | shows the check code (same code on two devices = same data) |
| `t`, `g`, `i` | motion, glow, and the opening again |
| `q` | quits |

The line starts with the amount; the rest comes in any order:

```text
89,90 groceries #food @nubank          expense (no sign)
+3500 salary @itau                     income
120 fridge #home @nubank 10x           10 installments of 120,00, one per month
45 pharmacy @itau yesterday            date: today, yesterday, 15/10 or 15/10/2025 (default: today)
```

Every entry needs an `@account`. Kotsu asks before creating an account or a category, and changing an installment or a monthly entry asks whether it is only that one. Amounts use a decimal comma and dates are day/month, as in Brazil. Monthly entries appear as you move through the months, up to 24 months ahead.

## Your data

- **Where it lives:** `%APPDATA%\kotsu` on Windows and `~/.local/share/kotsu` on Linux. `kotsu --data FOLDER` opens another folder.
- **Two devices:** press `x` and export on one, then import the file on the other. Importing joins the data: the latest change of each entry wins, and deleted entries stay deleted. It says what will change and asks first, and keeps a copy of the database in `backups`. Do it both ways and the check codes match. On Linux, choosing the file needs a desktop portal or `zenity`.
- **Backup:** the `b` key makes a copy in `backups` and keeps the 5 most recent. Kotsu never does it on its own.
- **Restore:** close Kotsu, move `kotsu.sqlite` (and `kotsu.sqlite-journal`, if there is one) to another folder, copy the chosen backup to `kotsu.sqlite` and open it again.
- **No password or encryption:** protect your computer and the exported files as you would any personal file.

### Coming from the terminal version

Up to 0.1.3 Kotsu was a terminal app in Python. This version opens the same data, so there is nothing to convert. Remove the old one with `pipx uninstall kotsu-cli` (your data stays) before installing on Linux, where both use the `kotsu` command. Never keep both open on the same data.

A data folder you had chosen, with `--data-folder` or the `KOTSU_DATA` variable, is still used:

- The data is the `kotsu.sqlite` in **that** folder, and that is the one to replace when restoring. The one in the folder above may be an old copy.
- With `--data-folder`, backups stay on this computer, in `backups` inside the folder above. With `KOTSU_DATA`, they are in `backups` next to the data.
- To go back to this computer's folder: press `x` and export; close Kotsu; remove the `KOTSU_DATA` variable, if you set it, and delete `local.toml` from the folder above; move any `kotsu.sqlite` or `money.sqlite` (its old name) found there to another folder, so that old data is not mixed in; open Kotsu and import the file.

The other options of the old command are gone: `x` exports, imports and compares, and `v` shows the check code.

### Android

There is a preview app for Android on the [Releases](https://github.com/Sera-DAI/kotsu/releases) page (`kotsu-0.3.0.apk`), paused for now. It exchanges data through the same file. It is distributed outside the Play Store, without a verified developer account, so Android may warn about it or block it. Before installing, check that the file is genuine with `apksigner verify --print-certs kotsu-0.3.0.apk`: the certificate SHA-256 must be `32:49:20:73:D5:E4:E9:A7:9B:98:C7:3C:A1:7F:CC:46:4A:C8:B1:0C:8F:C3:4B:32:8A:A8:3B:3F:22:06:FC:E6`.

After deleting an account on the phone, export there and import on the computer **before** importing the computer's file on the phone. The check codes can differ until both ways are done. In rare cases the paused app writes a file that Kotsu refuses ("unknown series"); then nothing changes on the computer.

## Development

Needs [Rust](https://rustup.rs) (rustup picks the right version by itself) and, for the checker, Python 3.11+ with `pip install ruff pytest`. The tests use neither the network nor your data.

```bash
git clone https://github.com/Sera-DAI/kotsu.git
cd kotsu
cargo run --release --manifest-path rust/Cargo.toml -- --sample   # made-up data
python tools/check.py                                             # everything, same as CI
```

| Folder | What it is |
|---|---|
| `rust/domain` | The rules: quick line, installments, joining data. No files, no clock, no screen |
| `rust/storage` | SQLite, migrations, exchange file, backup and lock |
| `rust/window` | The app, drawn with [egui](https://github.com/emilk/egui) |

Amounts are whole cents, never decimal numbers; every write is all or nothing; totals are never stored. The rules for contributors are in [AGENTS.md](AGENTS.md).

## License

[MIT](LICENSE). The font is [Chakra Petch](rust/window/assets/OFL.txt) (SIL Open Font License). The licenses of the libraries inside the program are in `LICENSES.txt`, in each release.
