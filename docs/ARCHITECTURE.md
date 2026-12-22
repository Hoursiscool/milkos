# MILKOS architecture (beta 0.1.0)

MILKOS is a Linux-based operating system. The beta uses an unmodified Alpine Linux kernel (`linux-virt`) together with a custom Rust userland that runs from a compressed initramfs. There is no HTML mockup and no desktop simulator: the kernel, Linux syscalls, framebuffer, PS/2 input and block device are real, and all MILKOS binaries are Rust programs compiled to static musl executables.

## Boot flow

1. Boot loader
   - ISO: GRUB 2 hybrid image (`grub-mkrescue`), boots on BIOS and UEFI machines. Menu entries: Start MILKOS, text shell, self-test, Start Windows/other installed system (`exit`), Restart.
   - Direct VM boot: QEMU `-kernel out/vmlinuz-virt -initrd out/initramfs.cpio.gz -append "console=ttyS0 rdinit=/init milkos.mode=..."`.
2. Linux kernel unpacks the initramfs (cpio + gzip) into rootfs (RAM).
3. `/init` runs as PID 1 (`crates/milkos-init`, Rust):
   - mounts `devtmpfs`, `proc`, `sysfs`, `devpts`, `tmpfs` on `/tmp` and `/var`, creates `/var/milkdrive`, sets hostname `milkos`;
   - loads kernel modules with `finit_module(2)` in the order listed in `/etc/milkos/modules.load` (resolved dependencies of virtio_blk, bochs DRM, i8042, atkbd, psmouse, evdev);
   - picks the mode from `milkos.mode=test|shell|desktop` (default `desktop`).
4. `desktop` mode: if `/dev/fb0` exists, runs `/bin/milkdesk`; when the desktop exits or there is no framebuffer, runs `/bin/milk-shell`. `test` mode runs the boot self-test and powers off. `shell` mode runs the serial shell.

## Kernel

The kernel comes from the Alpine `main` repository (`linux-virt`, latest-stable, x86_64). The build script (`scripts/build-image.sh`) reads the Alpine APKINDEX, downloads the kernel apk, runs `depmod`, resolves module dependencies from `modules.dep`, decompresses only the needed `.ko.gz` modules and writes `/etc/milkos/modules.load`. The kernel is used unmodified; MILKOS does not modify the kernel source in this beta.

## Crates

| Crate | Binary | Role |
|---|---|---|
| `milkos-sys` | (library) | libc bindings: mount, sethostname, finit_module via syscall 313, reboot/poweroff, open/read/ioctl/mmap |
| `milkfs` | (library) | MilkFS v1 filesystem core and fsck |
| `milkdrive` | (library) | MILKDRIVE container: header, create, check, duplicate, snapshot, grow |
| `milktorrent` | (library) | bencode, SHA-1, metainfo, magnet URIs, HTTP tracker announce, peer wire codec |
| `milkos-init` | `init` | PID 1, mounts, module loading, boot self-test, mode dispatch |
| `milk-shell` | `milk-shell` | line-based serial/console shell with MILKDRIVE and MilkFS commands |
| `milkfs-tools` | `milkfs` | host/guest CLI: mkvol, info, ls, cat, put, get, mkdir, rm, fsck |
| `milkdrive-tools` | `milkdrive`, `mktestdisk` | host/guest CLI: create, info, verify, ls, cat, put, fsck, dup, snapshot, resize; test disk builder |
| `milktorrent-cli` | `milktorrent` | CLI: create, info, verify, magnet, parse-magnet |
| `milkdesk` | `milkdesk` | framebuffer desktop: compositor-less glass window renderer, evdev input, built-in apps |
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

Pure Rust: bencode encode/decode, SHA-1, `.torrent` metainfo create/parse, piece verification, magnet URI build/parse, HTTP/1.0 tracker announce request/response parsing, peer wire handshake and message codec. Covered by unit and loopback integration tests. A full multi-peer download/seeding loop and GUI download manager are not implemented yet; the desktop Torrent app verifies a demo torrent against `/etc/motd`.

## Desktop (milkdesk)

- Opens `/dev/fb0` (32 bpp), reads geometry with `FBIOGET_VSCREENINFO`/`FBIOGET_FSCREENINFO`, maps it with `mmap(MAP_SHARED)`.
- Software rendering into the framebuffer: gradient wallpapers, glass-style rounded windows, title bar buttons, taskbar with Start orb, task buttons, clock, date, start menu, mouse cursor, 3x5 bitmap font. Double-buffered wallpaper; dirty-flag render pacing (50 ms).
- Input: non-blocking reads of `/dev/input/event*`: `EV_REL` for pointer motion, `BTN_LEFT`/`BTN_RIGHT`, `EV_KEY` for text and shortcuts (F1 start menu, F2 Files, F3 Terminal, F4 Calculator, F5 System Monitor, ESC closes the start menu).
- Window management: drag by title bar, close/minimize/maximize buttons, double-click title to maximize, drag to top edge to snap full screen, drag to left/right edge to snap half screen, taskbar buttons minimize/restore/focus, z-order focus on click.
- Built-in apps: Files (browses root of MilkFS inside `/dev/vda` MILKDRIVE with preview pane), Terminal (help/ver/ls/cat/drives/df/date/clear/echo), Calculator (integer + - * / with overflow and divide-by-zero handling), Text Editor (saves with Ctrl+S or F9 to `/tmp/milk-note.txt`, F10 reloads), Settings (3 wallpapers, About system data from `/proc`), System Monitor (live memory, uptime, load, processes, kernel from `/proc`), MilkDrive Manager (create real 4 MiB MILKDRIVE images in `/var/milkdrive`, list them), MilkFS Manager (fsck `/dev/vda`, write `/ui-note.txt` to MilkFS on `/dev/vda`), Torrent (verifies `/etc/milkos/demo.torrent` against `/etc/motd`), Clock (UTC time, date and month calendar).

## Security model in beta

The beta boots as a single root user from RAM. There are no user accounts, login, firewall, application sandboxing, malware scanning or secure update channel yet. Downloaded files are never executed automatically by any MILKOS component. Windows support is limited to the CI Wine probe; MILKOS does not ship Wine or an EXE/MSI installer runner yet.
