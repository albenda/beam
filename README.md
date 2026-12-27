<div align="center">
  <img src="assets/beam.svg" width="96" height="96" alt="" />
  <h1>Beam</h1>
  <p><strong>Send files between your computers and phones, on your own network.</strong><br />
  Linux, Windows and Mac. Any phone, with no app to install.</p>
  <p>
    <a href="https://github.com/albenda/beam/releases/latest"><img src="https://img.shields.io/github/v/release/albenda/beam?color=007AFF&label=Release" alt="Latest release" /></a>
    <a href="https://github.com/albenda/beam/actions/workflows/ci.yml"><img src="https://github.com/albenda/beam/actions/workflows/ci.yml/badge.svg" alt="Tests" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-007AFF.svg" alt="MIT license" /></a>
  </p>
</div>

<p align="center"><img src="docs/screenshots/light.webp" width="820" alt="Beam's window: nearby computers, and a file waiting for approval with a six-digit code" /></p>

## Download

| System | File | First start |
| :--- | :--- | :--- |
| **Windows** 10, 11 | [Beam-Windows-Setup.exe](https://github.com/albenda/beam/releases/latest/download/Beam-Windows-Setup.exe) | If SmartScreen appears: **More info**, then **Run anyway**. Allow Beam on **private networks**. |
| **Mac** (macOS 12 or later, Apple silicon and Intel) | [Beam-macOS.dmg](https://github.com/albenda/beam/releases/latest/download/Beam-macOS.dmg) | Drag Beam to Applications and open it. macOS will block it once: go to **System Settings > Privacy & Security** and click **Open Anyway**. Then allow access to devices on your local network. |
| **Ubuntu, Debian, Mint** | [Beam-Linux-x86_64.deb](https://github.com/albenda/beam/releases/latest/download/Beam-Linux-x86_64.deb) | `sudo apt install ./Beam-Linux-x86_64.deb` |
| **Other Linux** | one line, no root | `curl -fsSL https://albenda.github.io/beam/install.sh \| bash` |

The Windows and Mac warnings appear because the files are not signed with a paid certificate.
You can compare a download with `SHA256SUMS.txt` in the release, or [build it yourself](#build-it-yourself).

There is also a single-file Windows program that needs no installation:
[Beam-Windows-Portable.exe](https://github.com/albenda/beam/releases/latest/download/Beam-Windows-Portable.exe).

## How it works

**Computer to computer.** Open Beam on both. They find each other. Click the other computer and choose
files, or drag files or whole folders onto it. The first time, both screens show the same six digits:
if they match, nobody is in between, and you can choose to trust that computer from now on.

**Phone.** Click **Phone QR** and point the phone's camera at the code. A page opens in the phone's
browser where you can send photos and files to the computer, and download what you put there for it.

<p align="center">
  <img src="docs/screenshots/phone.webp" width="410" alt="The QR code for phones" />
  <img src="docs/screenshots/dark.webp" width="410" alt="The dark theme" />
</p>

The window is in English and in Hebrew, light or dark.

## What is protected, and what is not

| Transfer | Encrypted | Who can send to you |
| :--- | :--- | :--- |
| Computer to computer | Yes, TLS 1.3 in both directions | Computers on your network, after you approve. Trust is tied to a key, not to a name that others could copy. |
| Phone, by QR code | **No** | Anyone on your network who has the code. It expires after half an hour without use, or when you click **New code**. |

Use the phone code on a network you trust, such as home, and not on public Wi-Fi.
Nothing goes through a server or needs the internet. More in [SECURITY.md](SECURITY.md).

**Version 2 and earlier have a serious hole: a website you visit could make Beam open files.
Please update.** Version 3 does not connect to version 2, so update all your computers.

## AirDrop on Linux (experimental)

On Linux, Beam can also appear in the AirDrop list of a nearby iPhone or Mac, thanks to
[Owly](https://github.com/t4t5/owly). It needs a suitable Wi-Fi card (some Intel, MediaTek and Atheros
cards) and a system service that runs with extra permissions, so it is not part of the normal
installation:

```bash
git clone https://github.com/albenda/beam.git && cd beam
./scripts/install-airdrop-linux.sh          # and "remove" to take it out
```

This does not exist on Windows. A Mac already has AirDrop of its own.

## If something does not work

- **The computers don't see each other.** They must be on the same network. Guest networks and some
  offices block devices from each other. Turn off a VPN and try again.
- **Windows.** The network should be set to *Private*, and Beam allowed in the firewall.
- **Mac.** Check **System Settings > Privacy & Security > Local Network**.
- **Linux with a firewall.** Beam uses TCP 28005 (phones) and TCP and UDP 47820 (computers):
  `sudo ufw allow 28005/tcp && sudo ufw allow 47820`.

Files are saved in Downloads and never replace a file that is already there. Closing the window leaves
Beam running so that it can receive; **Quit Beam** stops it.

## Build it yourself

You need [Rust](https://rustup.rs).

```bash
git clone https://github.com/albenda/beam.git && cd beam
./scripts/install-linux.sh                                              # Linux
./packaging/macos/build-app.sh native                                   # Mac, makes dist/Beam.app
powershell -ExecutionPolicy Bypass -File scripts\install-windows.ps1    # Windows
```

| Folder | What is in it |
| :--- | :--- |
| `engine/` | The program itself, in Rust: discovery, encrypted transfers, the phone page's server. `cargo test` runs real copies of it against each other. |
| `ui/` | The window and the phone page |
| `beam-app.py`, `packaging/macos/` | The native windows for Linux and Mac. On Windows, Edge or Chrome shows the window. |
| `vendor/` | Owly's AirDrop code for Linux |

## License

[MIT](LICENSE). The code in `vendor/` is from [Owly](https://github.com/t4t5/owly), also MIT; see
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

AirDrop, iPhone and Mac are trademarks of Apple Inc. Beam is an independent project, not made,
approved or supported by Apple.
