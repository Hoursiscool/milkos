# MILKOS beta 0.2.0-cloud-alpha - installation guide (virtual machines only)

> **Important:** MILKOS beta is for virtual machines only. It has no disk installer and no dual-boot setup. Do not try to install it on your computer's internal drive. The beta does not modify, format or delete Windows or any other disk.

## 1. Download

Open the [Releases page](https://github.com/Hoursiscool/milkos/releases) and download from the latest `v0.2.0-cloud-alpha` pre-release:

| File | Use |
|---|---|
| `milkos-beta.iso` | Bootable hybrid ISO (BIOS and UEFI) with local desktop, text shell, self-test and cloud client GRUB entries |
| `vmlinuz-virt`, `initramfs.cpio.gz` | Direct QEMU kernel boot (local desktop or cloud client) |
| `milkos-userland-musl.tar.gz` | Static Rust binaries: `init` at the tar root, and `milkdesk`, `milk-shell`, `milkfs`, `milkdrive`, `milktorrent`, `mktestdisk`, `milkserv`, `milkclient`, `milkwin` under `bin/` |
| `milkos-vm-logs.tar.gz` | Serial and server logs from the cloud QEMU tests, including `cloud-server.log`, `cloud-client-serial.log`, `cloud-offline-serial.log`, `cloud-drive-fsck.txt` |
| `milkos-screenshots.tar.gz` | PNG screenshots from the cloud tests, including `cloud-00-client-desktop.png` ... `cloud-03-client-offline.png` |
| `winprobe.exe`, `wine-run.log`, `milkwin-run.log`, `milkprobe.msi` | Windows probe, Wine output, wine environment test log and test MSI |

## 2. Run the ISO in QEMU (local desktop)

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

1. **Start MILKOS beta 0.1.0** - local desktop mode (falls back to the text shell if no framebuffer exists).
2. **Start MILKOS Cloud Client (connect to cloud desktop)** - diskless thin client mode (`milkos.mode=client`). Needs a reachable `milkserv`; without one it shows the offline screen and retries.
3. **Start MILKOS (text shell)** - serial/console shell.
4. **MILKOS self-test** - runs the boot self-test against `/dev/vda` and powers off.
5. **Start Windows or another installed system** - leaves GRUB (`exit`) and returns to the firmware boot order. This does not boot Windows from the ISO.
6. **Restart**.

## 3. Run the cloud client and server (beta)

### Server on a Linux host

The server must run on a Linux x86_64 machine that the client can reach over TCP (for example a rented cloud VM). Freebuff does not provide such a VM, and GitHub Actions runners are temporary.

```
tar -xzf milkos-userland-musl.tar.gz
chmod +x init bin/*
mkdir -p /var/lib/milkos
./bin/milkserv --listen 0.0.0.0:7420 --data-dir /var/lib/milkos --token 'choose-a-long-secret' --width 1280 --height 800
```

- Without `--token`, the server prints a generated token as `MILKSERV-TOKEN-GENERATED`.
- All cloud data stays in `--data-dir` (`drives/system.milkdrive`, `winenvs/`, `backups/`, `downloads/`, `logs/`).
- The token is sent through a SHA-1 challenge-response, not TLS. Use a trusted network or an encrypted tunnel.

### Client in QEMU (diskless)

This example needs no disk drive at all and uses QEMU user networking, where the host is reachable at `10.0.2.2`:

```
qemu-system-x86_64 -accel tcg -m 512M -display none -no-reboot \
  -kernel vmlinuz-virt -initrd initramfs.cpio.gz \
  -append "console=ttyS0 rdinit=/init milkos.mode=client milkos.server=10.0.2.2:7420 milkos.token=choose-a-long-secret milkos.name=qemu-client milkos.ip=10.0.2.15 milkos.gw=10.0.2.2 loglevel=3" \
  -vga none -device bochs-display -netdev user,id=n0 -device virtio-net-pci,netdev=n0
```

Add `milkos.dhcp=1` instead of `milkos.ip`/`milkos.gw` to use DHCP (`udhcpc`); this path is implemented but not covered by CI. For the ISO, pick the cloud client GRUB entry; to bake server settings into the image, set `MILKOS_SERVER`, `MILKOS_TOKEN`, `MILKOS_CLIENT_NAME` when running `scripts/build-image.sh` (it writes `/etc/milkos/client.conf`).

See [docs/CLOUD.md](CLOUD.md) for protocol, commands and limits.

## 4. Direct kernel boot (optional, local desktop)

```
qemu-system-x86_64 -accel tcg -m 512M -display none -no-reboot \
  -kernel vmlinuz-virt -initrd initramfs.cpio.gz \
  -append "console=ttyS0 rdinit=/init milkos.mode=shell milkos.disk=/dev/vda loglevel=4" \
  -drive file=testdisk.milkdrive,format=raw,if=virtio -serial stdio
```

Modes: `milkos.mode=desktop` (default), `shell`, `test`, `client`. Disk device: `milkos.disk=/dev/vda` (default).

## 5. Run the self-test in a VM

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

## 6. Wine environments on the server (milkwin)

`milkwin` needs Wine on the server host (tested with Wine 10.0 on Ubuntu 24.04) and `wixl` (package `wixl`) if you want to build test MSI files. Standard commands:

```
./bin/milkwin --root /var/lib/milkos info
./bin/milkwin --root /var/lib/milkos env-create alpha --mb 2048
./bin/milkwin --root /var/lib/milkos install-exe alpha /path/to/app.exe
./bin/milkwin --root /var/lib/milkos install-msi alpha /path/to/app.msi
./bin/milkwin --root /var/lib/milkos apps alpha
./bin/milkwin --root /var/lib/milkos env-backup alpha
```

See `docs/CLOUD.md` for all commands.

## 7. Dual-boot with Windows (beta item - not available yet)

Booting alongside Windows is planned for a later beta. It is not in this release. When it is built it must:

- detect Windows and its partitions, check free space, explain changes and ask for confirmation before any disk write;
- use UEFI boot with a menu for MILKOS, Windows, Restart and Recovery;
- verify that Windows still boots and provide recovery for both boot loaders.

Until then, test MILKOS only in virtual machines.

## 8. Returning to Windows / recovery

- MILKOS beta does not write to any physical disk, so there is nothing to undo on Windows.
- Inside the VM, select **Start Windows or another installed system** in GRUB, or close the VM window.
- On the cloud server, stop `milkserv`; its data remains in `--data-dir`. Delete that directory to remove cloud data.
- To remove the beta, delete the downloaded files and any VM disk files you created.
- If you ever attach a real disk to a VM, treat it as experimental: the beta has no installer and no recovery tool.

## 9. Reproduce the cloud build

The workflow `.github/workflows/ci.yml` runs on every push to `main`. To publish a release, run the workflow manually (`workflow_dispatch`) with `release_tag` set, for example `v0.2.0-cloud-alpha`. The release job uploads the ISO, kernel, initramfs, userland, logs, screenshots and Wine test outputs.
