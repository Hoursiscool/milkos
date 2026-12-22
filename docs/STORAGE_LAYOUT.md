# MILKOS beta - cloud storage layout

MILKOS development and beta testing use cloud resources only. The user's internal disk, external drives and USB drives are not used as project storage or as the operating-system storage backend.

## Cloud implementation used

Freebuff provides no cloud computer or cloud VM, and its website hosting (Cloudflare Workers) cannot boot a Linux kernel. The cloud implementation used for MILKOS is **GitHub**:

- public repository `Hoursiscool/milkos` (source, docs, workflow);
- GitHub-hosted Actions runners (Ubuntu for Linux build/tests/QEMU, Windows for the native probe);
- GitHub Actions artifacts and GitHub Releases for build outputs.

## Where each storage area lives

| Storage area | Cloud location | Notes |
|---|---|---|
| 1. Linux development environment | GitHub-hosted Ubuntu runner (ephemeral) | Created per job, destroyed after the job |
| 2. Source-code storage | GitHub repository `Hoursiscool/milkos` | Git history is the source backup |
| 3. Rust compilation | Runner local disk and tool cache | Binaries uploaded as artifacts |
| 4. Kernel and boot files | Alpine `latest-stable/main` mirror downloaded on the runner; `vmlinuz-virt` + `initramfs.cpio.gz` stored in artifacts and Releases | Kernel is not stored on the user's PC |
| 5. OS builds and ISO | Runner `build-work/`; `milkos-beta.iso` uploaded as artifact and release asset | ISO built with `grub-mkrescue` on the runner |
| 6. Virtual disks | `testdisk.milkdrive` (8 MiB) created on the runner by `mktestdisk`; copies used per QEMU test | Attached to QEMU as a virtio drive; never on the user's PC |
| 7. Windows compatibility tests | `windows-latest` runner (native PE) and Ubuntu runner with Wine | `winprobe.exe` and `wine-run.log` uploaded as artifacts |
| 8. Backups | Git history, Actions artifacts (90-day retention), Releases (kept) | Release assets: ISO, kernel, initramfs, userland, logs, screenshots, probe |
| 9. Documentation | `README.md` and `docs/` in the repository | Architecture, status, install, user manual, storage layout, release notes |

## What runs on the user's computer

- Only the browser and the Freebuff client. The workspace on the user's computer is not used for MILKOS source, builds, virtual disks or ISO files.
- Temporary files created locally during debugging (for example downloaded test logs in the system temp folder) are deleted after use.
- Nothing is installed on the user's computer, and no partition or boot entry is changed.

## Artifact retention

Actions artifacts expire (90 days by default; the current artifacts expire on 2027-03-22). GitHub Releases keep the published beta files.
