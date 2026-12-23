# MILKOS beta 0.2.0-cloud-alpha

MILKOS is a small Linux-based desktop operating system under development. The beta boots a real Alpine Linux kernel (`linux-virt` 7.3.10) with a Rust `/init` (PID 1) and a Rust userland in an initramfs. It draws its own framebuffer desktop (`milkdesk`) and includes beta storage components (MILKDRIVE, MilkFS) and a pure-Rust BitTorrent library and tool (`milktorrent`) with metainfo, piece verification, an HTTP tracker, and verified TCP download/seeding.

The 0.2.0-cloud-alpha increment adds **MILKOS Cloud**: a headless cloud desktop server (`milkserv`), a diskless boot client (`milkclient`), and a server-side Wine environment manager (`milkwin`). See [docs/CLOUD.md](docs/CLOUD.md).

Everything is built and tested in the cloud with GitHub Actions. Nothing is installed on your computer, and the beta does not touch your disks.

**Beta status:** cloud alpha. Many requested features are not built yet (see below).

## Verified in cloud CI

The base items below passed in GitHub Actions run `51222862106` (commit `e255e5c`). The torrent transfer engine and the full pipeline were re-verified in run `51233415777` (commit `a1045eb`), and the stalled-peer timeout fix in run `51235416227` (commit `2dcf62bf`), on GitHub-hosted runners.

| Area | Result | Evidence |
|---|---|---|
| Rust unit/integration tests | Pass | `cargo test --workspace`, includes cloud session test (auth reject, frames, remote keys, reconnect resume, fsck) and 8 torrent transfer tests |
| Static Rust userland | Pass | musl build of `init`, `milkdesk`, `milk-shell`, `milkfs`, `milkdrive`, `milktorrent`, `mktestdisk`, `milkserv`, `milkclient`, `milkwin`; no dynamic links |
| Real kernel boot in QEMU | Pass | kernel `7.3.10-0-virt`, 18 modules loaded in client mode, `MILKOS-TEST-PASS` |
| MILKDRIVE in VM | Pass | `MILKDRIVE-OK label=MILKTEST ... 2048 blocks, 8 MiB` |
| MilkFS in VM | Pass | fsck ok (6 files, 3 dirs), read `/etc/motd`, write `/hello-from-boot.txt`, fsck ok (7 files); write read back on host |
| Torrent engine | Pass | create/parse, info hash, piece verify, corruption detection, magnet parse (`TORRENT-OK`) |
| Torrent transfer | Pass | local tracker + seeder + downloader over loopback TCP: 5 pieces, 300000 bytes, SHA-1 verified, resume keeps valid pieces, corrupt peer rejected and re-fetched from a good peer, stalled peer dropped after the timeout, multi-file torrent, unsafe paths rejected, seeder refuses corrupt source (`cargo test -p milktorrent`, 8 tests, and `HOST-TORRENT-TRANSFER-PASS`; first engine pass in run `51233415777`, stall fix in run `51235416227`) |
| Text shell mode | Pass | `SHELL-TEST-PASS` (help, ver, drives, fsckfs, lsfs, catfs, torrent, mem, poweroff) |
| Desktop mode | Pass | `DESKTOP-TEST-PASS`, 8 screenshots, keys F1-F5 and terminal `ver` |
| Cloud server + diskless client | Pass | client VM with no disk connected to `milkserv`, rendered the cloud desktop, remote F2/F3 keys opened Files and Terminal on the server, terminal `ver` worked, offline screen shown without server, cloud MILKDRIVE fsck `ok=true` |
| ISO boot (BIOS) | Pass | GRUB -> kernel -> init -> desktop (`ISO-bios-TEST-PASS`) |
| ISO boot (UEFI) | Pass | OVMF -> GRUB -> kernel -> init -> desktop (`ISO-uefi-TEST-PASS`) |
| `winprobe.exe` on native Windows | Pass | windows-latest runner, `WINPROBE-PASS` |
| `winprobe.exe` under Wine on Linux | Pass | Ubuntu runner + wine64, `WINPROBE-PASS` |
| `milkwin` Wine environments | Pass | Wine 10.0: create, duplicate, EXE run, MSI (`wixl`-built) install/run/uninstall, backup, restore, delete confirmation (`MILKWIN-TEST-PASS`) |

## Not built yet

- Always-on cloud hosting: Freebuff has no cloud VM. GitHub Actions runners are temporary and only test the cloud server. Hosting `milkserv` for daily use needs a cloud VM from a provider of your choice.
- TLS for the cloud connection; remote audio and MIDI streaming; streaming Wine GUI apps to the client; DXVK, VKD3D-Proton, Proton, ASIO, hardware drivers.
- Disk installer, dual-boot setup and Windows recovery tools (beta item; test only in VMs).
- Wine/Proton runtime inside the MILKOS image and a graphical EXE/MSI manager.
- Full app suite (browser, PDF/image viewer, archive manager, network/Bluetooth/audio managers, backup tools, etc.).
- Download Manager GUI, torrent scheduling and priorities, HTTPS/UDP trackers, DHT, peer exchange, magnet metadata exchange, peer encryption, web seeds and upload rate limits.
- MilkFS journaling, permissions, repair; kernel filesystem driver.
- User accounts, firewall, application sandboxing, malware scanning, secure updates.
- 3,000-step tutorial and 2,000-page manual.

## Download and run

Get the beta files from the [Releases page](https://github.com/Hoursiscool/milkos/releases):

- `milkos-beta.iso` - bootable hybrid ISO (BIOS and UEFI), with a GRUB entry for the cloud client
- `vmlinuz-virt`, `initramfs.cpio.gz` - kernel and initramfs for direct QEMU boot
- `milkos-userland-musl.tar.gz` - static Rust binaries
- `milkos-vm-logs.tar.gz`, `milkos-screenshots.tar.gz` - logs and PNGs from the cloud tests (including `cloud-*.png`)
- `winprobe.exe`, `wine-run.log`, `milkwin-run.log`, `milkprobe.msi`

Run the ISO in a virtual machine (do not install on a real disk):

```
qemu-system-x86_64 -m 1024 -cdrom milkos-beta.iso
```

For the desktop, attach a framebuffer device:

```
qemu-system-x86_64 -m 1024 -cdrom milkos-beta.iso -vga none -device bochs-display
```

See [docs/INSTALL.md](docs/INSTALL.md) for details, [docs/CLOUD.md](docs/CLOUD.md) for the cloud server and client, and [docs/USER_MANUAL.md](docs/USER_MANUAL.md) for keys and apps.

## Cloud development

Freebuff does not provide a cloud VM or cloud computer, and its website hosting (Cloudflare Workers) cannot boot kernels. MILKOS therefore uses GitHub as its cloud implementation: the public repository stores source and docs, GitHub-hosted Ubuntu/Windows runners compile and test, QEMU runs the OS, and GitHub Actions artifacts and Releases store builds, logs, screenshots and the ISO. See [docs/STORAGE_LAYOUT.md](docs/STORAGE_LAYOUT.md).

## Repository layout

| Path | Content |
|---|---|
| `crates/milkos-sys` | Linux syscall bindings (mount, finit_module, reboot, open/read/ioctl/mmap) |
| `crates/milkfs` | MilkFS v1 filesystem library and fsck |
| `crates/milkdrive` | MILKDRIVE container library |
| `crates/milktorrent` | bencode, SHA-1, metainfo, magnet, tracker client, peer wire codec, verified download/seeding engine, small HTTP tracker |
| `crates/milkcloud` | MILKOS Cloud protocol: framing, RLE frame codec, SHA-1 challenge-response |
| `crates/milkos-init` | Rust `/init` (PID 1), including `milkos.mode=client` cloud boot |
| `crates/milk-shell` | text shell |
| `crates/milkfs-tools`, `crates/milkdrive-tools`, `crates/milktorrent-cli` | command-line tools |
| `crates/milkdesk` | framebuffer desktop and built-in apps (library + binary) |
| `crates/milkserver` | `milkserv` cloud desktop server |
| `crates/milkclient` | `milkclient` diskless thin client |
| `crates/milkwin` | `milkwin` Wine environment manager |
| `crates/winprobe` | Windows PE probe used in CI |
| `scripts/` | image build, QEMU shell/desktop/cloud tests, ISO BIOS/UEFI test, MSI fixture |
| `.github/workflows/ci.yml` | cloud build, test and release pipeline |
| `docs/` | architecture, cloud guide, status, install, user manual, storage layout, release notes |

## Documentation

- [docs/CLOUD.md](docs/CLOUD.md) - MILKOS Cloud server, diskless client, Wine environment manager, limits
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) - how the beta works
- [docs/STATUS.md](docs/STATUS.md) - verified status and compatibility report
- [docs/INSTALL.md](docs/INSTALL.md) - VM-only beta install guide
- [docs/USER_MANUAL.md](docs/USER_MANUAL.md) - desktop controls and apps
- [docs/STORAGE_LAYOUT.md](docs/STORAGE_LAYOUT.md) - where cloud builds and data live
- [docs/RELEASE_NOTES.md](docs/RELEASE_NOTES.md)

License: MIT (see [LICENSE](LICENSE)).
