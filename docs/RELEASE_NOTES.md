# MILKOS Cloud beta 0.2.0-cloud-alpha

MILKOS is a beta Linux-based desktop operating system with a Rust userland. This release adds the first MILKOS Cloud increment: a remote desktop server, a diskless boot client, and a server-side Windows (Wine) environment manager. The base OS version stays 0.1.0; the new cloud binaries report 0.2.0.

This is a **beta**. It is for virtual machines and test servers only. It does not install on your computer's drive and does not modify Windows.

## What is new

- `milkserv` - headless MILKOS Cloud server. Runs the MILKOS desktop (`milkdesk`) in a memory framebuffer, streams RLE frames over TCP, accepts key and mouse input, keeps the session in memory for reconnect, stores cloud data in `--data-dir` (`drives/system.milkdrive`, `winenvs/`, `backups/`, `downloads/`, `logs/`). Uses SHA-1 challenge-response token auth.
- `milkclient` - diskless thin client. Connects to `milkserv`, draws frames to `/dev/fb0`, forwards keyboard and mouse input, draws a local offline screen when the server is unreachable, retries and resumes the saved session id.
- MILKOS boot client mode (`milkos.mode=client`): kernel + initramfs only, virtio-net with BusyBox static `ip` (static address) or `udhcpc` (`milkos.dhcp=1`), starts `milkclient`. New GRUB entry: "Start MILKOS Cloud Client (connect to cloud desktop)".
- `milkwin` - server-side Wine environment manager: `info`, `env-create`, `env-list`, `env-info`, `env-duplicate`, `env-delete`, `env-backup`, `env-restore`, `install-exe`, `run`, `install-msi`, `uninstall-msi`, `apps`.
- `milkcloud` protocol crate with framing, RLE frame codec, authentication digest and the `cloud_session` integration test.

## Verified in cloud CI

All jobs passed in GitHub Actions run `51222862106` (commit `e255e5c`):

- Rust tests and static musl userland, host CLI smoke test (now includes `milkserv`, `milkclient`, `milkwin`).
- Image build and QEMU VM tests: boot self-test, shell, desktop, **cloud server and diskless client VM test** (client VM without any disk; remote F2/F3 keys; offline screen; cloud MILKDRIVE fsck ok), ISO BIOS and UEFI boot.
- Native Windows probe on windows-latest: `WINPROBE-PASS`.
- Wine compatibility job: `winprobe.exe` under Wine and `milkwin` environments on Wine 10.0 - create, duplicate, EXE run, MSI build with `wixl`, MSI install, run installed app, MSI uninstall, backup, restore, delete confirmation (`MILKWIN-TEST-PASS`).

See `docs/CLOUD.md` for the architecture, commands and limits, `docs/STATUS.md` for the full status report, and `docs/INSTALL.md` for VM-only instructions.

## Limits

- No always-on cloud VM is provided by Freebuff; GitHub Actions runners are temporary. Hosting `milkserv` continuously requires a cloud VM from a provider of your choice.
- Token auth has no TLS encryption yet; run the server on a trusted network.
- Session resume is kept in server memory only; a server restart loses the session.
- No remote audio or MIDI streaming. Wine GUI apps are not streamed to the client; no DXVK, VKD3D-Proton or Proton; no ASIO or hardware drivers.
- Environment size (`--mb`) is metadata, not a hard quota.
- Memory framebuffer and software RLE encoding are simple and not tuned for slow networks.
- Disk installer, dual-boot setup and Windows boot recovery are still not built. Test only in VMs.

## Not included in this beta

- Disk installer and dual-boot setup for physical computers.
- Wine/Proton runtime inside the MILKOS image; graphical Wine app streaming; GUI Windows app manager.
- Full application suite (network manager, browser, PDF viewer, image viewer, audio settings, backup tools and others).
- Full torrent download/seeding loop and download manager.
- The full 3,000-step tutorial and 2,000-page manual.
