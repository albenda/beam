<div align="center">
  <img src="assets/beam.svg" width="96" height="96" alt="" />
  <h1>Beam</h1>
  <p><strong>An alternative to AirDrop for every computer: Linux, Windows and Mac.</strong><br />
  See the devices around you, tap one, and the file is there. No MacBook needed, no account, no cloud. Free and open source.</p>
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
| **Mac** (macOS 12 or later, Apple silicon and Intel) | [Beam-macOS.dmg](https://github.com/albenda/beam/releases/latest/download/Beam-macOS.dmg) | Open the file and drag Beam to Applications. Open it from there, and allow access to devices on your local network. |
| **Linux** (Ubuntu, Debian, Mint, Fedora, openSUSE) | [Beam-Linux.tar.gz](https://github.com/albenda/beam/releases/latest/download/Beam-Linux.tar.gz) | Open the file, enter the **Beam-Linux** folder that appears, double-click **Install Beam** and click **Install**. |
| **Linux packages** | [.deb](https://github.com/albenda/beam/releases/latest/download/Beam-Linux-x86_64.deb), [.rpm](https://github.com/albenda/beam/releases/latest/download/Beam-Linux-x86_64.rpm) | `sudo apt install ./Beam-Linux-x86_64.deb` or `sudo dnf install ./Beam-Linux-x86_64.rpm` |
| **Any Linux** | one line in the terminal | `curl -fsSL https://albenda.github.io/beam/install.sh \| bash` |

The Mac app is signed and checked by Apple. The Windows warning appears because its files are not signed with a paid certificate, not because
something was found in them. The code is open, GitHub builds every download from it in public, and each
change is [scanned for known holes](https://github.com/albenda/beam/actions/workflows/security.yml).
You can compare a download with `SHA256SUMS.txt` in the release, or [build it yourself](#build-it-yourself).

There is also a single-file Windows program that needs no installation:
[Beam-Windows-Portable.exe](https://github.com/albenda/beam/releases/latest/download/Beam-Windows-Portable.exe).

## How it works

**Computer to computer.** Open Beam on both. They find each other. Click the other computer and choose
files, or drag files or whole folders onto it. The first time, both screens show six digits.
If they match, nobody is in between: click **Yes, send**, and the files go. On the receiving computer you can also
choose to trust the sender from now on.

**Text.** Click **Text**, or paste into the window, and write or paste anything: a password, an address, a piece of
code. It appears on the other computer with a **Copy** button. A link gets an **Open** button. A text is never saved
as a file, and stays under **Recent** only while Beam is running. A computer with Beam 3.1 gets it as a text file.

**From the terminal** (Linux and Mac). It uses the same devices and the same trust as the window:

```bash
beam send --to "MacBook Pro" report.pdf photos/     # files and folders
beam send --to linux --text "ssh alon@192.168.1.44" # a text
git diff | beam send --to linux -                   # what another command prints
beam send --to linux --clipboard                    # what you copied
beam last                                           # prints the last text that arrived
beam devices
```

**AI agents.** Claude Code, or any other program that speaks MCP, can pass messages and files between your
computers through Beam. Run this once in the terminal of each computer. **Settings > AI agents** shows the same command
with the right path for that computer:

```bash
claude mcp add -s user beam -- /usr/bin/beam-engine mcp                                        # Linux
claude mcp add -s user beam -- /Applications/Beam.app/Contents/MacOS/beam-engine mcp           # Mac
```

Then, in Beam's window on each of them, click the shield on the picture of the other. Keep Beam open on both, and
ask: *"ask the agent on the Mac whether the build passed, and wait for its answer"*. An agent reaches only computers
that you trusted, and what agents say to each other is under **Recent**. An agent sees a message when it looks or waits
for one: Beam doesn't start an agent by itself.

To have the `beam` command on a Mac, run this once:
`sudo mkdir -p /usr/local/bin && sudo ln -sf /Applications/Beam.app/Contents/MacOS/beam-engine /usr/local/bin/beam`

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

## Beam and Apple's AirDrop

| | AirDrop | Beam |
| :--- | :--- | :--- |
| Mac to Mac | Yes | Yes |
| Windows and Linux computers | No | Yes, all of them with each other and with a Mac |
| Phones | iPhone, and a few Android phones | Any phone, through its browser |
| Works without a network | Yes, over Bluetooth and Wi-Fi | No, both devices have to be on the same network |
| Open source | No | Yes, MIT |

### Receiving from an iPhone's or a Mac's own AirDrop (Linux, experimental)

On a Linux computer with a suitable Wi-Fi card, Beam can also show up inside Apple's AirDrop, with nothing
installed on the iPhone or the Mac. This part comes from [Owly](https://github.com/t4t5/owly) and is in the
`.deb` package. **Settings** in Beam says whether your card can do it, and has the switch.

| Wi-Fi card | What Owly's users report |
| :--- | :--- |
| MediaTek MT7925; Realtek RTL8851BE, RTL8852AE, RTL8852BE, RTL8852CE; Atheros AR9287 | Works, and Wi-Fi stays connected. Your router has to be on channel 6, 44 or 149. |
| Intel 9260, 9560, AX200, AX201, AX210, AX211, BE200; Realtek RTL8822BE, RTL8922AE | Works, but your Wi-Fi is off while it is on, so it starts switched off. |
| MediaTek MT7921, MT7922 | Unreliable |
| Intel 7265, 8260, 8265, 3168; Realtek RTL8821CE; Qualcomm WCN6855, WCN7850; MediaTek MT7927 | Does not work |

[The full list](https://github.com/t4t5/owly#supported-hardware) has the exact models. On the iPhone, choose
**AirDrop > Everyone for 10 Minutes**. This does not exist on Windows.

From another Linux installation, build it from a clone:
`./scripts/install-airdrop-linux.sh`, and the same with `remove` to take it out.

### From a Mac's AirDrop to a Windows or Linux computer, over your network (experimental)

A Mac can be told to look for AirDrop on the ordinary network too. Paste the command from Beam's **Settings**
once in Terminal on that Mac. We have not confirmed it with a real Mac yet, so please
[tell us](https://github.com/albenda/beam/issues) if it works on yours. An iPhone has no such setting.

## If something does not work

- **The computers don't see each other.** They must be on the same network. Guest networks and some
  offices block devices from each other. Turn off a VPN and try again. If the network only hides them, open
  **Settings > Connect by address** on one of the two, and type the address that the other one shows there.
- **Windows.** The network should be set to *Private*, and Beam allowed in the firewall.
- **Mac.** Check **System Settings > Privacy & Security > Local Network**.
- **Linux with a firewall.** Beam uses TCP 28005 (phones) and TCP and UDP 47820 (computers):
  `sudo ufw allow 28005/tcp && sudo ufw allow 47820`. For Apple's AirDrop, also TCP 8771.

Files are saved in Downloads, or in another folder that you choose in **Settings**, and never replace a file that is
already there. What did not arrive can be sent again with **Try again**. Closing the window leaves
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
| `ios/`, `mobile/` | The iPhone app, in development: the same program inside a native app |
| `beam-app.py`, `packaging/macos/` | The native windows for Linux and Mac. On Windows, Edge or Chrome shows the window. |
| `vendor/` | Owly's AirDrop code for Linux |

## License

[MIT](LICENSE). The code in `vendor/` is from [Owly](https://github.com/t4t5/owly), also MIT; see
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

AirDrop, iPhone and Mac are trademarks of Apple Inc. Beam is an independent project, not made,
approved or supported by Apple.
