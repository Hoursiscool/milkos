# MILKOS architecture (beta 0.2.0-cloud-alpha)

MILKOS is a Linux-based operating system. The beta uses an unmodified Alpine Linux kernel (`linux-virt`) together with a custom Rust userland that runs from a compressed initramfs. There is no HTML mockup and no desktop simulator: the kernel, Linux syscalls, framebuffer, PS/2 input and block device are real, and all MILKOS binaries are Rust programs compiled to static musl executables.

On top of the local desktop, MILKOS Cloud splits the system into a headless server (`milkserv`) that runs the desktop and storage, and a diskless boot client (`milkclient`) that only displays frames and sends input. See [docs/CLOUD.md](CLOUD.md) for commands and limits.

## Boot flow (local)

1. Boot loader
   - ISO: GRUB 2 hybrid image (`grub-mkrescue`), boots on BIOS and UEFI machines. Menu entries: Start MILKOS, cloud client, text shell, self-test, Start Windows/other installed system (`exit`), Restart.
   - Direct VM boot: QEMU `-kernel out/vmlinuz-virt -initrd out/initramfs.cpio.gz -append "console=ttyS0 rdinit=/init milkos.mode=..."`.
2. Linux kernel unpacks the initramfs (cpio + gzip) into rootfs (RAM).
3. `/init` runs as PID 1 (`crates/milkos-init`, Rust):
   - mounts `devtmpfs`, `proc`, `sysfs`, `devpts`, `tmpfs` on `/tmp` and `/var`, creates `/var/milkdrive`, sets hostname `milkos`;
   - loads kernel modules with `finit_module(2)` in the order listed in `/etc/milkos/modules.load` (resolved dependencies of virtio_blk, bochs DRM, i8042, atkbd, psmouse, evdev, virtio_net);
   - picks the mode from `milkos.mode=test|shell|desktop|client` (default `desktop`).
4. `desktop` mode: if `/dev/fb0` exists, runs `/bin/milkdesk`; when the desktop exits or there is no framebuffer, runs `/bin/milk-shell`. `test` mode runs the boot self-test and powers off. `shell` mode runs the serial shell.
5. `client` mode (`cloud_client` in the init): configures the network with BusyBox utilities (`/bin/busybox ip link/addr/route`, static `milkos.ip`/`milkos.prefix`/`milkos.gw`, default 10.0.2.15/24 via 10.0.2.2) or, when `milkos.dhcp=1`, `udhcpc` with a small script the init writes to `/tmp/udhcpc.sh` (`ip addr add` and `ip route add`). Then it starts `/bin/milkclient --server <milkos.server> --token <milkos.token> --name <milkos.name>` (the token is passed as a process argument; the init log line `[init] cmdline:` hides it as `milkos.token=***`). If `/bin/milkclient` is missing, or when the client process exits, the init logs it and powers off; it does not start the text shell. The build includes `busybox-static` (Alpine 1.38.0-r13) at `/bin/busybox`.

## MILKOS Cloud architecture

- `milkserv` (server, `crates/milkserver`): creates the data directory layout (`drives/`, `winenvs/`, `backups/`, `downloads/`, `logs/`), makes `drives/system.milkdrive` (16 MiB, label `MILKCLOUD`, MilkFS with `etc/motd`, `docs/cloud.txt`, `welcome.txt`, `big.txt`) when missing, sets `MILKOS_DISK` and `MILKOS_MILKDRIVE_DIR` so `milkdesk` works on the cloud drive, sets `MILKOS_NO_LOCAL_INPUT`, opens a memory framebuffer (`Framebuffer::memory`) and runs the desktop ticks. It listens on TCP, authenticates each client, sends RLE-encoded frames when the desktop is dirty, injects input events, and keeps each session id in memory so a reconnecting client resumes it. Logs start with `MILKSERV-`.
- `milkclient` (client, `crates/milkclient`): opens `/dev/fb0` (it logs `MILKCLIENT-ERROR` and exits when no framebuffer exists), reads `/dev/input/event*`, connects to the server, answers the challenge, copies each received frame (`frame.width` x `frame.height`) into a buffer sized to its own framebuffer at the top-left, clips what does not fit and keeps the rest black (`MILKCLIENT-FIT server=WxH local=WxH` is logged on the first frame when the sizes differ), blits that buffer (`blit_rgb`), sends evdev key/relative-mouse/button events, reads `--config` `/etc/milkos/client.conf` (`server=`, `token=`, `name=`) and environment `MILKOS_SERVER`/`MILKOS_CLOUD_TOKEN`, saves the session id in `/tmp/milkclient.session`, retries with backoff, and draws a local offline screen with the desktop `Framebuffer` drawing helpers when the server is unreachable. Logs start with `MILKCLIENT-`.
- `milkcloud` (`crates/milkcloud`): wire format `length u32 BE | type u8 | payload`; message types `T_CHALLENGE` 0x01, `T_HELLO` 0x02, `T_WELCOME` 0x03, `T_ERROR` 0x04, `T_KEY` 0x05, `T_MOUSE` 0x06, `T_BUTTON` 0x07, `T_PING` 0x08, `T_PONG` 0x09, `T_FRAME` 0x0a, `T_BYE` 0x0b; max payload 8 MiB; 32-byte nonce; SHA-1 `auth_digest(nonce || token)`; frames are `Frame { width, height, runs: Vec<Run> }` with RLE runs `{ color: u32, len: u32 }`.
- Session resume: the client sends its saved session id; the server accepts it only while that session is still in its memory table. Nothing is persisted across a server restart.
- `milkwin` (server-side Wine manager, `crates/milkwin`): file-based environments under `<root>/winenvs/<name>/` with a `prefix` (Wine prefix: `drive_c`, registry) and metadata; `env-create` runs `wineboot --init` in the prefix; `install-exe`/`run` call Wine with the file path; `install-msi`/`uninstall-msi` call `msiexec /i|/x Z:\path /qn`; `env-duplicate`, `env-backup` and `env-restore` copy the prefix directory; `env-delete` requires `--yes`. `--mb` is metadata only. Logs start with `MILKWIN-`.

## Kernel

The kernel comes from the Alpine `main` repository (`linux-virt`, latest-stable, x86_64). The build script (`scripts/build-image.sh`) reads the Alpine APKINDEX, downloads the kernel apk, runs `depmod`, resolves module dependencies from `modules.dep`, decompresses only the needed `.ko.gz` modules (virtio_blk, bochs DRM, i8042, atkbd, psmouse, evdev, virtio_net and their dependencies) and writes `/etc/milkos/modules.load`. The kernel is used unmodified; MILKOS does not modify the kernel source in this beta. The image also downloads `busybox-static` for the network setup in client mode.

## Crates

| Crate | Binary | Role |
|---|---|---|
| `milkos-sys` | (library) | libc bindings: mount, sethostname, finit_module via syscall 313, reboot/poweroff, open/read/ioctl/mmap |
| `milkfs` | (library) | MilkFS v1 filesystem core and fsck |
| `milkdrive` | (library) | MILKDRIVE container: header, create, check, duplicate, snapshot, grow |
| `milktorrent` | (library) | bencode, SHA-1, metainfo, magnet URIs, HTTP tracker client, peer wire codec, verified TCP download/seeding engine, small in-memory HTTP tracker |
| `milkcloud` | (library) | cloud framing, RLE frame codec, authentication digest |
| `milkos-init` | `init` | PID 1, mounts, module loading, boot self-test, mode dispatch, cloud client network setup |
| `milk-shell` | `milk-shell` | line-based serial/console shell with MILKDRIVE and MilkFS commands |
| `milkfs-tools` | `milkfs` | host/guest CLI: mkvol, info, ls, cat, put, get, mkdir, rm, fsck |
| `milkdrive-tools` | `milkdrive`, `mktestdisk` | host/guest CLI: create, info, verify, ls, cat, put, fsck, dup, snapshot, resize; test disk builder |
| `milktorrent-cli` | `milktorrent` | CLI: create, info, verify, magnet, parse-magnet, download, seed, tracker |
| `milkdesk` | `milkdesk` | framebuffer desktop (library + binary): glass window renderer, evdev input, remote input injection, built-in apps, memory framebuffer for the server |
| `milkserver` | `milkserv` | cloud desktop server |
| `milkclient` | `milkclient` | diskless thin client |
| `milkwin` | `milkwin` | Wine environment manager |
| `winprobe` | `winprobe` | tiny Windows probe used for native Windows and Wine tests in CI |

## MilkFS v1

On-disk format (little-endian, 4096-byte blocks):

| Block | Content |
|---|---|
| 0 | reserved |
| 1 | superblock: magic `MILKFS01`, version, block size, total blocks, inode count, table locations, root inode, free counts, label (32 bytes), CRC32 over bytes 0..92 at offset 92 |
| 2.. | block allocation bitmap (1 bit per block, LSB first) |
| next | inode table (128-byte inodes, 32 per block, CRC32 per inode) |
| next | data blocks |

Inodes store a mode (file or directory), byte size and up to 12 extents. Directory entries are 64 bytes (inode, name length, kind, name up to 58 bytes). `fsck` checks superblock layout, inode checksums, extent bounds and overlaps, size vs. capacity, bitmap consistency, free counts, duplicate names and directory references. `expand` grows a volume inside a larger buffer while the bitmap stays in one block (up to 128 MiB in beta).

Known MilkFS beta limits:

- No journal and no repair tool yet: `fsck` reports errors, it does not fix them.
- No permissions, ownership, timestamps, symlinks or hard links: inode modes are only file/directory.
- Maximum 12 extents per file, 58-byte names, 1 bitmap block for expansion.
- Volume images are read fully into RAM by current tools; not a block-cached kernel filesystem driver yet.

## MILKDRIVE v1

A MILKDRIVE image is a 4096-byte header followed by a MilkFS volume. Header: magic `MILKDRV1`, version, block size, payload block count, label (32 bytes), CRC32 over bytes 0..60, payload offset 64 (=4096). `duplicate` and `snapshot` are full image copies in beta (no copy-on-write yet). `resize` grows the payload and calls MilkFS `expand`.

## Torrent engine

Pure Rust: bencode encode/decode, SHA-1, `.torrent` metainfo create/parse, piece verification, magnet URI build/parse, HTTP/1.0 tracker client, peer wire handshake and message codec, a small in-memory HTTP tracker (`tracker.rs`), and a verified transfer engine (`transfer.rs`, `store.rs`, `seed.rs`).

- Download (`milktorrent download`): connects to peers, does the BEP 3 handshake, sends Interested, requests pieces in 16 KiB pipelined blocks, checks each piece with SHA-1 before writing it, rejects a corrupt peer (the piece is fetched from the next peer), drops a peer that stops sending new piece data after the timeout, resumes from valid pieces already on disk, and supports single-file and multi-file torrents (multi-file paths are written directly under the destination directory). Paths with `..`, empty parts, backslashes or drive separators are rejected before any disk work.
- Seeding (`milktorrent seed`): verifies the source files against the torrent first, then serves Request messages with Piece messages. It is read-only on disk. It binds to `127.0.0.1:6881` by default; use `--bind` for a LAN address and `--connections N` to stop after N peers.
- Tracker (`milktorrent tracker`): in-memory HTTP tracker with compact peer lists, `started`/`stopped` events and an announce interval. No authentication and no persistence.
- Limits: HTTP/1.0 trackers only (`http://`); no HTTPS or UDP trackers, DHT, peer exchange, magnet metadata exchange, peer encryption, web seeds, upload rate limits, scheduling or priority controls. One peer is downloaded from at a time; a swarm with several peers is tried in list order. The GUI download manager is not built; the desktop Torrent app still only verifies `/etc/milkos/demo.torrent` against `/etc/motd`.
- Covered by loopback integration tests (`crates/milktorrent/tests/transfer.rs`) and a host CLI smoke test in CI (tracker + seeder + downloader over loopback).

## Desktop (milkdesk)

- Opens `/dev/fb0` (32 bpp), reads geometry with `FBIOGET_VSCREENINFO`/`FBIOGET_FSCREENINFO`, maps it with `mmap(MAP_SHARED)`. The library also offers `Framebuffer::memory(width, height)`, `snapshot_rgb` and `blit_rgb` used by the cloud server and client.
- Software rendering into the framebuffer: gradient wallpapers, glass-style rounded windows, title bar buttons, taskbar with Start orb, task buttons, clock, date, start menu, mouse cursor, 3x5 bitmap font. Double-buffered wallpaper; dirty-flag render pacing (50 ms).
- Input: non-blocking reads of `/dev/input/event*`: `EV_REL` for pointer motion, `BTN_LEFT`/`BTN_RIGHT`, `EV_KEY` for text and shortcuts (F1 start menu, F2 Files, F3 Terminal, F4 Calculator, F5 System Monitor, ESC closes the start menu). Remote input uses `Desktop::inject_key`, `inject_mouse_move`, `inject_mouse_button`. `MILKOS_NO_LOCAL_INPUT` disables local evdev in the server; `MILKOS_DISK` and `MILKOS_MILKDRIVE_DIR` redirect storage paths.
- Window management: drag by title bar, close/minimize/maximize buttons, double-click title to maximize, drag to top edge to snap full screen, drag to left/right edge to snap half screen, taskbar buttons minimize/restore/focus, z-order focus on click.
- Built-in apps: Files (browses root of MilkFS inside the MILKDRIVE with preview pane), Terminal (help/ver/ls/cat/drives/df/date/clear/echo), Calculator (integer + - * / with overflow and divide-by-zero handling), Text Editor (saves with Ctrl+S or F9 to `/tmp/milk-note.txt`, F10 reloads), Settings (3 wallpapers, About system data from `/proc`), System Monitor (live memory, uptime, load, processes, kernel from `/proc`), MilkDrive Manager (create real 4 MiB MILKDRIVE images in `/var/milkdrive`, list them), MilkFS Manager (fsck the drive, write `/ui-note.txt`), Torrent (verifies `/etc/milkos/demo.torrent` against `/etc/motd`), Clock (UTC time, date and month calendar).

## Security model in beta

The local beta boots as a single root user from RAM. There are no user accounts, login, firewall, application sandboxing, malware scanning or secure update channel yet. Downloaded files are never executed automatically by any MILKOS component. The cloud server uses one shared token with SHA-1 challenge-response over unencrypted TCP; there is no TLS, no per-user storage isolation and the cloud session is kept only in server memory. The MILKOS image does not ship Wine: Wine environments are created on the server host by `milkwin` using the host's Wine installation.
