# MILKOS beta 0.1.0

MILKOS is a beta Linux-based desktop operating system with a Rust userland.
This is a **beta**: it boots in virtual machines from the included ISO or kernel + initramfs, and it is not ready to install on a daily-driver computer yet.

## What is in this release

- `milkos-beta.iso` - bootable hybrid ISO (BIOS and UEFI via GRUB) with the MILKOS desktop, text shell and self-test entries.
- `vmlinuz-virt` + `initramfs.cpio.gz` - Alpine Linux kernel plus the MILKOS Rust initramfs (use with QEMU `-kernel`/`-initrd`).
- `milkos-userland-musl.tar.gz` - statically linked Rust binaries: `init` at the tar root and `milkdesk`, `milk-shell`, `milkfs`, `milkdrive`, `milktorrent`, `mktestdisk` under `bin/`.
- `milkos-vm-logs.tar.gz` - serial logs from the cloud QEMU tests in this CI run.
- `milkos-screenshots.tar.gz` - PNG screenshots captured from the QEMU desktop test.
- `winprobe.exe` - Windows PE probe built from the same workspace and run natively on Windows and under Wine in CI.
- `wine-run.log` - output of the Wine run.

## Verified in cloud CI

All jobs passed in GitHub Actions run `51128056475` (commit `423887c`):

- Rust tests and static musl userland build.
- QEMU boot self-test: real kernel `7.3.10-0-virt`, 15 modules loaded, MILKDRIVE + MilkFS read/write/fsck, torrent check, `MILKOS-TEST-PASS`.
- Shell mode test: `SHELL-TEST-PASS`.
- Desktop mode test: `DESKTOP-TEST-PASS` with 8 screenshots.
- ISO boot tests: `ISO-bios-TEST-PASS` and `ISO-uefi-TEST-PASS`.
- Windows probe: `WINPROBE-PASS` on a native Windows runner and under Wine on Linux.

See `docs/STATUS.md` for details and `docs/INSTALL.md` for VM-only instructions. Tarball layout: `init` at the tar root and the other binaries under `bin/`.

## Not included in this beta

- Disk installer and dual-boot setup for physical computers (planned for a later beta; test only in VMs until then).
- Wine/Proton runtime inside the MILKOS image (only a Wine test of a native PE probe is done in CI).
- A complete Windows EXE/MSI manager and independent Windows-compatible C: environments.
- Full application suite (network manager, browser, PDF viewer, image viewer, audio settings, backup tools and others).
- Full torrent download/seeding loop and download manager.
- The full 3,000-step tutorial and 2,000-page manual.
