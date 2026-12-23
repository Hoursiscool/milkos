# MILKOS beta 0.2.0-cloud-alpha - user manual

## Starting MILKOS

MILKOS boots from the ISO or from `vmlinuz-virt` + `initramfs.cpio.gz` in a virtual machine (see `docs/INSTALL.md`). The local desktop keeps its root filesystem in RAM, so every change is lost after a power-off. The cloud client uses the server's data directory for storage instead.

## Desktop controls (local desktop and cloud desktop)

| Input | Action |
|---|---|
| F1 | Open/close the start menu |
| F2 | Open Files |
| F3 | Open Terminal |
| F4 | Open Calculator |
| F5 | Open System Monitor |
| ESC | Close the start menu |
| Mouse click | Start button (bottom-left), desktop icons, start menu entries, taskbar buttons, window buttons, app controls |
| Drag title bar | Move a window; release at the top edge to maximize, at the left/right edge to snap to half screen |
| Double-click title bar | Maximize/restore |

Desktop icons: FILES, TERMINAL, MILKDRIVE, SETTINGS. The taskbar shows the Start button, one button per open window and the clock and date (the time is UTC). These controls work the same through the cloud client: the client sends your key and mouse input to the server, and the server sends back the desktop picture.

## Start menu apps

- **Files** - shows the MILKDRIVE and MilkFS on `/dev/vda` (local) or the cloud `drives/system.milkdrive` (server, label `MILKCLOUD`): drive label, size, free blocks, fsck result, root entries with sizes. Click an entry to select it; text files show a preview. Read-only in this beta.
- **Terminal** - commands: `help`, `ver`, `ls`, `cat <path>`, `drives`, `df`, `date`, `clear`, `echo <text>`. `drives` reads `/dev/vda` (or the cloud drive configured by the server).
- **Calculator** - integer `+ - * /`, `C` or the on-screen C button clears, `=` or Enter evaluates. Use the on-screen buttons or the keyboard (top-row digits, numpad digits, `+ - * /`, Enter, `c`).
- **Text Editor** - type text; Ctrl+S or F9 saves to `/tmp/milk-note.txt` (RAM); F10 reloads that file.
- **Settings** - three wallpaper themes (click a swatch); shows system information from `/proc`.
- **System Monitor** - kernel release, uptime, load average, process count, memory from `/proc`; updates once per second while visible.
- **MilkDrive** - lists `/var/milkdrive/*.milkdrive`; **NEW DRIVE 4 MIB** creates a new MILKDRIVE image formatted with MilkFS in RAM; **REFRESH LIST** rescans.
- **MilkFS** - **RUN FSCK** checks the MilkFS inside the drive; **WRITE /UI-NOTE.TXT** writes a note to MilkFS.
- **Torrent** - shows the demo torrent (`/etc/milkos/demo.torrent`), verifies it against `/etc/motd` and shows `PIECES VERIFIED` or `VERIFY FAILED`; click the status badge to verify again.
- **Clock** - UTC time, date and month calendar.

## Torrent transfer (command line)

The `milktorrent` tool can create torrents, run a small tracker, seed a file, and download with SHA-1 piece checks. The MILKOS image contains `/bin/milktorrent`, but the desktop Terminal and the text shell cannot start external programs yet; for now run the static Linux binary from `milkos-userland-musl.tar.gz` on a Linux machine. The desktop **Torrent** app still only verifies `/etc/milkos/demo.torrent`.

```
# 1. Create a .torrent file (announce URL points at the local tracker)
milktorrent create big.bin http://127.0.0.1:6969/announce big.torrent 262144

# 2. Start the in-memory tracker (LAN or local tests; stop with Ctrl+C)
milktorrent tracker 127.0.0.1:6969 --interval 60

# 3. Seed a directory that holds the file (--announce registers with the tracker)
milktorrent seed big.torrent seed-dir --bind 127.0.0.1:6881 --announce

# 4. Download in another directory (peers come from the tracker)
mkdir -p dl
milktorrent download big.torrent dl

# Direct peer mode without a tracker
milktorrent download big.torrent dl --no-tracker --peer 127.0.0.1:6881
```

- `download` checks every piece with SHA-1 before writing it. A corrupt peer is skipped and the piece is fetched from the next peer. Run the same command again to resume: valid pieces already on disk are kept. Ctrl+C stops a download; the same command resumes it. A peer that stops sending new piece data (for example only keep-alive messages) is dropped after the timeout.
- Single-file torrents are saved as `<dest_dir>/<name>`. Multi-file torrents are saved directly under `<dest_dir>` with the paths from the torrent (for example `<dest_dir>/a.txt` and `<dest_dir>/sub/b.txt`), without a folder named after the torrent.
- `seed` checks the source files first and refuses to start when they do not match the torrent. It never modifies the files. Add `--connections 1` to stop after one peer, or press Ctrl+C. It binds to 127.0.0.1 by default; use `--bind 0.0.0.0:6881` to accept LAN peers.
- `tracker` is an in-memory HTTP tracker with no login and no persistence; it is for local tests and trusted LANs only.
- Limits: HTTP trackers only (`http://`), no HTTPS or UDP trackers, no DHT, no peer exchange, no magnet metadata download (magnet URIs can be parsed, not downloaded from), no encryption, no web seeds, no speed or upload limits, no scheduling. One peer is used at a time; if it fails, the next peer in the list is tried. There is no download manager GUI yet.

## MILKOS Cloud client

Choose **Start MILKOS Cloud Client (connect to cloud desktop)** in the GRUB menu. The client boots from the same kernel and initramfs, configures the network, and connects to the server address from the boot parameters:

- `milkos.server=<ip>:<port>` - server address
- `milkos.token=<token>` - access token
- `milkos.name=<name>` - name for the server log
- `milkos.ip`, `milkos.gw`, `milkos.prefix` - static IPv4 settings, or `milkos.dhcp=1` for DHCP

On the server, `milkserv` must run with the same token:

```
./milkserv --listen 0.0.0.0:7420 --data-dir /var/lib/milkos --token 'choose-a-long-secret'
```

When the server is reachable, the client screen shows the cloud desktop and your local keyboard and mouse control it. When the server is not reachable, the client draws a dark screen with **NO CLOUD CONNECTION**, the server address and the reason, and retries automatically. If the connection drops, the client reconnects and tries to resume the session; the session is lost if the server was restarted.

Limits: the client has no local apps and no local storage. It does not work without the network. Audio is not streamed. The desktop size is set on the server (`--width`, `--height`, default 1280x800); the client draws it at the top-left of its framebuffer.

## Server-side Windows environments (milkwin)

`milkwin` is a command-line tool on the server. It is not in the desktop menu yet. A Wine environment is an independent prefix ("virtual C:\") with its own `drive_c`, registry and installed programs inside the server data directory. It is not a genuine Windows installation.

```
milkwin --root /var/lib/milkos info
milkwin --root /var/lib/milkos env-create alpha --mb 2048
milkwin --root /var/lib/milkos env-list
milkwin --root /var/lib/milkos env-duplicate alpha beta
milkwin --root /var/lib/milkos install-exe alpha /path/to/setup.exe
milkwin --root /var/lib/milkos install-msi alpha /path/to/app.msi
milkwin --root /var/lib/milkos apps alpha
milkwin --root /var/lib/milkos run alpha '/path/to/prefix/drive_c/Program Files/App/app.exe'
milkwin --root /var/lib/milkos uninstall-msi alpha /path/to/app.msi
milkwin --root /var/lib/milkos env-backup alpha
milkwin --root /var/lib/milkos env-restore winenv-alpha-<timestamp> gamma
milkwin --root /var/lib/milkos env-delete beta --yes
```

`--mb` is stored metadata, not a hard quota. Only console programs and simple MSI installers are tested. GUI apps are not shown on the cloud desktop yet.

## Text shell

Boot with `milkos.mode=shell` or choose the text shell entry in GRUB. Commands:

`help ver ls cat echo write mkdir rm df mem drives lsfs catfs fsckfs torrent date motd clear poweroff reboot`

Examples:

```
drives
fsckfs /dev/vda
lsfs /dev/vda /
catfs /dev/vda /etc/motd
torrent /etc/motd
poweroff
```

## Boot self-test

`milkos.mode=test` runs the automated check: kernel and memory info, MILKDRIVE header, MilkFS fsck/read/write, torrent verification, `/proc` check. It prints `MILKOS-TEST-PASS` and powers off.

## Limits in this beta

- Local desktop root is RAM-only: files in `/tmp` and `/var` are lost on power-off. Cloud data lives in `--data-dir` on the server.
- Single root user; no login, permissions or audio. The cloud connection uses one shared token and no TLS.
- Files app is read-only; there is no copy/move/delete UI yet.
- No graphical Wine manager, no Wine in the MILKOS image, no streaming of Wine GUI apps.
- No disk installer and no dual-boot setup.
