# MILKOS beta 0.1.0

MILKOS is a beta Linux-based desktop operating system with a Rust userland.
This is a **beta**: it boots in virtual machines from the included ISO or kernel + initramfs, and it is not ready to install on a daily-driver computer yet.

## What is in this release

- `milkos-beta.iso` - bootable hybrid ISO (BIOS and UEFI via GRUB) with the MILKOS desktop, text shell and self-test entries.
- `vmlinuz-virt` + `initramfs.cpio.gz` - Alpine Linux kernel plus the MILKOS Rust initramfs (use with QEMU `-kernel`/`-initrd`).
- `milkos-userland-musl.tar.gz` - statically linked Rust binaries: `init`, `milkdesk`, `milk-shell`, `milkfs`, `milkdrive`, `milktorrent`, `mktestdisk`.
- `milkos-vm-logs.tar.gz` - serial logs from the cloud QEMU tests in this CI run.
- `milkos-screenshots.tar.gz` - PNG screenshots captured from the QEMU desktop test.
- `winprobe.exe` - Windows PE probe built from the same workspace and run under Wine in CI.

## Verified in cloud CI

See the run logs and the README status table. Every claim in the README links to a CI job that produced it.

## Not included in this beta

- Disk installer and dual-boot setup for physical computers (planned for beta 2; test only in VMs until then).
- Wine/Proton runtime inside the MILKOS image (only a Wine test of a native PE probe is done in CI).
- A complete Windows EXE/MSI manager and independent Windows-compatible C: environments.
- Full application suite (network manager, browser, PDF viewer, image viewer, audio settings, backup tools and others).
- The full 3,000-step tutorial and 2,000-page manual.
