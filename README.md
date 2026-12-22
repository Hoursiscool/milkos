# MILKOS beta 0.1.0

MILKOS is a small Linux-based desktop operating system under development. The beta boots a real Alpine Linux kernel (`linux-virt` 7.3.10) with a Rust `/init` (PID 1) and a Rust userland in an initramfs. It draws its own framebuffer desktop (`milkdesk`) and includes beta storage components (MILKDRIVE, MilkFS) and a BitTorrent metainfo/verification library (`milktorrent`).

Everything is built and tested in the cloud with GitHub Actions. Nothing is installed on your computer, and the beta does not touch your disks.

**Beta status:** bring-up release. Many requested features are not built yet (see below).

## Verified in cloud CI

All items below passed in GitHub Actions run `51128056475` (commit `423887c`) on GitHub-hosted runners. No local computer was used for builds or tests.

| Area | Result | Evidence |
|---|---|---|
| Rust unit/integration tests | Pass | `cargo test --workspace` |
| Static Rust userland | Pass | musl build of `init`, `milkdesk`, `milk-shell`, `milkfs`, `milkdrive`, `milktorrent`, `mktestdisk`; no dynamic links |
| Real kernel boot in QEMU | Pass | kernel `7.3.10-0-virt`, 15 modules loaded by Rust init, `MILKOS-TEST-PASS` |
| MILKDRIVE in VM | Pass | `MILKDRIVE-OK label=MILKTEST ... 2048 blocks, 8 MiB` |
| MilkFS in VM | Pass | fsck ok (6 files, 3 dirs), read `/etc/motd`, write `/hello-from-boot.txt`, fsck ok (7 files); write read back on host |
| Torrent engine | Pass | create/parse, info hash, piece verify, corruption detection, magnet parse (`TORRENT-OK`) |
| Text shell mode | Pass | `SHELL-TEST-PASS` (help, ver, drives, fsckfs, lsfs, catfs, torrent, mem, poweroff) |
| Desktop mode | Pass | `DESKTOP-TEST-PASS`, 8 screenshots, keys F1-F5 and terminal `ver` |
| ISO boot (BIOS) | Pass | GRUB -> kernel -> init -> desktop (`ISO-bios-TEST-PASS`) |
| ISO boot (UEFI) | Pass | OVMF -> GRUB -> kernel -> init -> desktop (`ISO-uefi-TEST-PASS`) |
| `winprobe.exe` on native Windows | Pass | windows-latest runner, `WINPROBE-PASS` |
| `winprobe.exe` under Wine on Linux | Pass | Ubuntu runner + wine64, `WINPROBE-PASS` |

## Not built yet

- Disk installer, dual-boot setup and Windows recovery tools (beta item; test only in VMs).
- Wine/Proton runtime inside MILKOS, EXE/MSI manager, virtual C: environments.
- Full app suite (browser, PDF/image viewer, archive manager, network/Bluetooth/audio managers, backup tools, etc.).
- Full torrent download/seeding loop and download manager.
- MilkFS journaling, permissions, repair; kernel filesystem driver.
- 3,000-step tutorial and 2,000-page manual.

## Download and run

Get the beta files from the [Releases page](https://github.com/Hoursiscool/milkos/releases):

- `milkos-beta.iso` - bootable hybrid ISO (BIOS and UEFI)
- `vmlinuz-virt`, `initramfs.cpio.gz` - kernel and initramfs for direct QEMU boot
- `milkos-userland-musl.tar.gz` - static Rust binaries
- `milkos-vm-logs.tar.gz`, `milkos-screenshots.tar.gz` - logs and PNGs from the cloud tests
- `winprobe.exe`, `wine-run.log`

Run the ISO in a virtual machine (do not install on a real disk):

```
qemu-system-x86_64 -m 1024 -cdrom milkos-beta.iso
```

For the desktop, attach a framebuffer device:

```
qemu-system-x86_64 -m 1024 -cdrom milkos-beta.iso -vga none -device bochs-display
```

See [docs/INSTALL.md](docs/INSTALL.md) for details and [docs/USER_MANUAL.md](docs/USER_MANUAL.md) for keys and apps.

## Cloud development

Freebuff does not provide a cloud VM or cloud computer, and its website hosting (Cloudflare Workers) cannot boot kernels. MILKOS therefore uses GitHub as its cloud implementation: the public repository stores source and docs, GitHub-hosted Ubuntu/Windows runners compile and test, QEMU runs the OS, and GitHub Actions artifacts and Releases store builds, logs, screenshots and the ISO. See [docs/STORAGE_LAYOUT.md](docs/STORAGE_LAYOUT.md).

## Repository layout

| Path | Content |
|---|---|
| `crates/milkos-sys` | Linux syscall bindings (mount, finit_module, reboot, open/read/ioctl/mmap) |
| `crates/milkfs` | MilkFS v1 filesystem library and fsck |
| `crates/milkdrive` | MILKDRIVE container library |
| `crates/milktorrent` | bencode, SHA-1, metainfo, magnet, tracker, peer wire codec |
| `crates/milkos-init` | Rust `/init` (PID 1) |
| `crates/milk-shell` | text shell |
| `crates/milkfs-tools`, `crates/milkdrive-tools`, `crates/milktorrent-cli` | command-line tools |
| `crates/milkdesk` | framebuffer desktop and built-in apps |
| `crates/winprobe` | Windows PE probe used in CI |
| `scripts/` | image build, QEMU shell/desktop tests, ISO BIOS/UEFI test |
| `.github/workflows/ci.yml` | cloud build, test and release pipeline |
| `docs/` | architecture, status, install, user manual, storage layout, release notes |

## Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) - how the beta works
- [docs/STATUS.md](docs/STATUS.md) - verified status and compatibility report
- [docs/INSTALL.md](docs/INSTALL.md) - VM-only beta install guide
- [docs/USER_MANUAL.md](docs/USER_MANUAL.md) - desktop controls and apps
- [docs/STORAGE_LAYOUT.md](docs/STORAGE_LAYOUT.md) - where cloud builds and data live
- [docs/RELEASE_NOTES.md](docs/RELEASE_NOTES.md)

No license file is included yet.
