# MILKOS beta 0.1.0 - installation guide (virtual machines only)

> **Important:** MILKOS beta is for virtual machines only. It has no disk installer and no dual-boot setup. Do not try to install it on your computer's internal drive. The beta does not modify, format or delete Windows or any other disk.

## 1. Download

Open the [Releases page](https://github.com/Hoursiscool/milkos/releases) and download from the latest `v0.1.0-beta` pre-release:

| File | Use |
|---|---|
| `milkos-beta.iso` | Bootable hybrid ISO (BIOS and UEFI) |
| `vmlinuz-virt`, `initramfs.cpio.gz` | Direct QEMU kernel boot |
| `milkos-userland-musl.tar.gz` | Static Rust binaries: `init` at the tar root, and `milkdesk`, `milk-shell`, `milkfs`, `milkdrive`, `milktorrent`, `mktestdisk` under `bin/` |
| `milkos-vm-logs.tar.gz` | Serial logs from the cloud QEMU tests |
| `milkos-screenshots.tar.gz` | PNG screenshots from the cloud desktop test |
| `winprobe.exe`, `wine-run.log` | Windows probe and its Wine output |

## 2. Run the ISO in QEMU

Install QEMU on the machine you use for testing, then run:

```
qemu-system-x86_64 -m 1024 -cdrom milkos-beta.iso
```

For the graphical desktop, attach a framebuffer device:

```
qemu-system-x86_64 -m 1024 -cdrom milkos-beta.iso -vga none -device bochs-display
```

On Linux you can add `-accel kvm` for speed. On Windows, add `-accel whpx` if the Windows Hypervisor Platform is enabled; otherwise QEMU uses TCG, which is slower.

The GRUB menu has these entries:

1. **Start MILKOS beta 0.1.0** - desktop mode (falls back to the text shell if no framebuffer exists).
2. **Start MILKOS (text shell)** - serial/console shell.
3. **MILKOS self-test** - runs the boot self-test against `/dev/vda` and powers off.
4. **Start Windows or another installed system** - leaves GRUB (`exit`) and returns to the firmware boot order. This does not boot Windows from the ISO.
5. **Restart**.

## 3. Direct kernel boot (optional)

```
qemu-system-x86_64 -accel tcg -m 512M -display none -no-reboot \
  -kernel vmlinuz-virt -initrd initramfs.cpio.gz \
  -append "console=ttyS0 rdinit=/init milkos.mode=shell milkos.disk=/dev/vda loglevel=4" \
  -drive file=testdisk.milkdrive,format=raw,if=virtio -serial stdio
```

Modes: `milkos.mode=desktop` (default), `shell`, `test`. Disk device: `milkos.disk=/dev/vda` (default).

## 4. Run the self-test in a VM

```
tar -xzf milkos-userland-musl.tar.gz
chmod +x init bin/*
./bin/mktestdisk testdisk.milkdrive
qemu-system-x86_64 -accel tcg -m 512M -display none -no-reboot \
  -kernel vmlinuz-virt -initrd initramfs.cpio.gz \
  -append "console=ttyS0 rdinit=/init milkos.mode=test milkos.disk=/dev/vda loglevel=4" \
  -drive file=testdisk.milkdrive,format=raw,if=virtio \
  -serial file:test-serial.log
```

The log must end with `MILKOS-TEST-PASS`. Then check the write from the host:

```
./bin/milkdrive fsck testdisk.milkdrive
./bin/milkdrive cat testdisk.milkdrive /hello-from-boot.txt
```

## 5. Dual-boot with Windows (beta item - not available yet)

Booting alongside Windows is planned for a later beta. It is not in this release. When it is built it must:

- detect Windows and its partitions, check free space, explain changes and ask for confirmation before any disk write;
- use UEFI boot with a menu for MILKOS, Windows, Restart and Recovery;
- verify that Windows still boots and provide recovery for both boot loaders.

Until then, test MILKOS only in virtual machines.

## 6. Returning to Windows / recovery

- MILKOS beta does not write to any physical disk, so there is nothing to undo on Windows.
- Inside the VM, select **Start Windows or another installed system** in GRUB, or close the VM window.
- To remove the beta, delete the downloaded files and any VM disk files you created.
- If you ever attach a real disk to a VM, treat it as experimental: the beta has no installer and no recovery tool.

## 7. Reproduce the cloud build

The workflow `.github/workflows/ci.yml` runs on every push to `main`. To publish a release, run the workflow manually (`workflow_dispatch`) with `release_tag` set, for example `v0.1.0-beta`.
