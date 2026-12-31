# Security

## Supported versions

Only the latest release. **Version 2.1.0 and earlier should not be used:** any website open in a browser
on the same computer could send commands to Beam, including opening files, and transfers between
computers were neither encrypted nor tied to a verified device.

## How Beam protects you

- **Between computers:** TLS 1.3 with a key on each side, created on the first start. The six digits on
  both screens are derived from both keys and from this transfer, so a match means that nobody is in
  between. The first time you send files to a device, no file leaves before you say that the digits
  match. Names of files, and links, are part of the request itself, which the other device sees before
  that. A text is held back like a file: the request says only how long it is. A link written in the
  window goes as a text to a computer that was never compared, so it is held back too. Trusting a device stores its key, not its name.
- **The window:** it talks to the program over `127.0.0.1` with a secret that only your user can read.
  Requests from other websites are refused. Before Beam's own programs tell the engine anything, the
  engine has to show that it knows that secret, so another program on the same port learns nothing.
- **Texts:** a received text is shown and can be copied, and is never opened or run. Characters that are
  commands to a terminal are taken out of it. Texts are kept in memory only, not on the
  disk. AirDrop and Beam 3.1 know no texts, so they get a text file.
- **Connecting by address** only makes two computers visible to each other. Trust and the six digits are
  the same as for any other device.
- **AI agents:** `beam mcp` talks only to the program that started it, and opens no port. An agent gets less than you
  do: it reaches and hears only computers that you trusted, and it can't trust one, answer a request or change a
  setting. It can't send Beam's own keys or the folders where keys and passwords usually lie, such as `.ssh`. A text that a person sent is
  mentioned to an agent and not shown, until the agent asks for that text. Everything that arrives is handed over as
  information from another computer, not as an instruction. A trusted computer can still try to talk an agent into
  something, so leave the agent's own questions about permissions on, and trust only computers that are yours.
- **Received files:** names are cleaned so that nothing is written outside Downloads, or the folder
  you chose, existing files are
  never replaced, an interrupted file is removed, and Windows and macOS are told that the file came from
  another device, so they warn before running it. Beam itself never runs a received program.

## What it does not protect

- **Phone transfers are not encrypted.** A browser on a phone would show a security warning for a
  computer's own certificate. Someone on the same network who can listen to the traffic can read those
  files. The link holds a random 128-bit secret and expires.
- Others on your network can see that Beam is running, and the name you gave the computer, unless
  visibility is off.
- AirDrop on Linux does not prove who the sender is, so Beam always asks before it accepts from it, unless you
  chose to accept everything.

## Reporting a problem

Please report privately through
[GitHub](https://github.com/albenda/beam/security/advisories/new), not in a public issue.
