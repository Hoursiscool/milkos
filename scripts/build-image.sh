#!/usr/bin/env bash
# Build the MILKOS beta boot image: Alpine linux-virt kernel + Rust initramfs + GRUB ISO.
# Usage: scripts/build-image.sh <stage_dir> <out_dir>
#   stage_dir must contain: init, bin/{milkdesk,milk-shell,milkfs,milkdrive,milktorrent,milkclient}
# Optional cloud client defaults baked into /etc/milkos/client.conf inside the image:
#   MILKOS_SERVER=host:port MILKOS_TOKEN=token [MILKOS_CLIENT_NAME=name] scripts/build-image.sh stage out
set -euo pipefail

STAGE="${1:?usage: build-image.sh <stage_dir> <out_dir>}"
OUT="${2:?usage: build-image.sh <stage_dir> <out_dir>}"
ALPINE_MAIN="${ALPINE_MIRROR:-https://dl-cdn.alpinelinux.org/alpine/latest-stable/main}"
WORK="$PWD/build-work"
ROOT="$WORK/root"
KROOT="$WORK/kroot"
mkdir -p "$OUT/userland" "$WORK" "$ROOT" "$KROOT"
LOG="$WORK/build-image.log"
: > "$LOG"
exec > >(tee -a "$LOG") 2>&1
trap 'rc=$?; echo "::error::build-image.sh failed at line $LINENO (rc=$rc)"; tail -n 8 "$LOG" 2>/dev/null | while IFS= read -r l; do echo "::error::${l}"; done; exit $rc' ERR

for f in init bin/milkdesk bin/milk-shell bin/milkfs bin/milkdrive bin/milktorrent bin/milkclient; do
  if [ ! -f "$STAGE/$f" ]; then echo "missing $STAGE/$f"; exit 1; fi
done

echo "== Fetch Alpine APKINDEX =="
curl -fsSL "$ALPINE_MAIN/x86_64/APKINDEX.tar.gz" -o "$WORK/APKINDEX.tar.gz"
tar -xzf "$WORK/APKINDEX.tar.gz" -C "$WORK" APKINDEX
apk_field() {
  local pkg="$1" field="$2"
  awk -v want="$pkg" -v fld="$field" 'BEGIN{RS="";FS="\n"} { p=""; v=""; f=""; for(i=1;i<=NF;i++){ if($i ~ /^P:/) p=substr($i,3); if($i ~ /^V:/) v=substr($i,3); if($i ~ /^F:/) f=substr($i,3); } if(p==want && v!=""){ if(fld=="F"){ if(f=="") f=p "-" v ".apk"; print f } else { print v } found=1; exit } }' "$WORK/APKINDEX"
}
PKG=$(apk_field linux-virt F)
if [ -z "$PKG" ]; then echo "linux-virt package not found in APKINDEX"; exit 1; fi
echo "Alpine kernel package: $PKG"
curl -fsSL "$ALPINE_MAIN/x86_64/$PKG" -o "$WORK/$PKG"
ls -l "$WORK/$PKG"
tar -xzf "$WORK/$PKG" -C "$KROOT"
echo "Extracted kernel apk top-level:"
ls -la "$KROOT" | sed -n '1,20p'
if [ -d "$KROOT/boot" ]; then ls -l "$KROOT/boot"; fi
KVER=""
for d in "$KROOT"/lib/modules/*/; do
  if [ -d "$d" ]; then KVER=$(basename "$d"); break; fi
done
if [ -z "$KVER" ]; then echo "no kernel version directory found under $KROOT/lib/modules"; exit 1; fi
echo "Kernel version: $KVER"
if [ ! -f "$KROOT/boot/vmlinuz-virt" ]; then echo "missing $KROOT/boot/vmlinuz-virt"; exit 1; fi
cp "$KROOT/boot/vmlinuz-virt" "$OUT/vmlinuz-virt"

echo "== Fetch Alpine busybox-static (network setup tools for the cloud client) =="
BBPKG=$(apk_field busybox-static F)
if [ -z "$BBPKG" ]; then echo "busybox-static package not found in APKINDEX"; exit 1; fi
echo "Alpine busybox package: $BBPKG"
curl -fsSL "$ALPINE_MAIN/x86_64/$BBPKG" -o "$WORK/busybox.apk"
mkdir -p "$WORK/bbroot"
tar -xzf "$WORK/busybox.apk" -C "$WORK/bbroot" bin/busybox.static 2>/dev/null || true
if [ ! -f "$WORK/bbroot/bin/busybox.static" ]; then echo "busybox.static not found in $BBPKG"; exit 1; fi

echo "== Kernel module files (first 15) =="
find "$KROOT/lib/modules/$KVER" -name '*.ko*' | sed -n '1,15p'
DEPFILE="$KROOT/lib/modules/$KVER/modules.dep"
if [ ! -f "$DEPFILE" ]; then
  echo "== Generate modules.dep with depmod =="
  depmod -b "$KROOT" "$KVER" || true
fi
if [ ! -f "$DEPFILE" ]; then echo "modules.dep not available for $KVER"; exit 1; fi

SEEN=" "
ORDER=()
resolve() {
  local name="$1"
  case "$SEEN" in *" $name "*) return 0;; esac
  SEEN="$SEEN$name "
  local line
  line=$(grep -E "(^|/)${name}\\.ko(\\.gz)?:" "$DEPFILE" | head -1 || true)
  if [ -z "$line" ]; then echo "  (module $name not found in $KVER)"; return 0; fi
  local path="${line%%:*}"
  local deps="${line#*:}"
  local dep dn
  for dep in $deps; do
    dn=$(basename "$dep"); dn="${dn%.gz}"; dn="${dn%.ko}"
    resolve "$dn"
  done
  ORDER+=("$path")
}
for seed in virtio_blk bochs i8042 atkbd psmouse evdev virtio_net; do
  resolve "$seed"
done
echo "== Resolved kernel modules (load order) =="
for p in "${ORDER[@]}"; do echo "  $p"; done

mkdir -p "$ROOT/lib/modules/$KVER" "$ROOT/etc/milkos" "$ROOT/bin" "$ROOT/dev" "$ROOT/proc" "$ROOT/sys" "$ROOT/tmp" "$ROOT/var/milkdrive"
: > "$ROOT/etc/milkos/modules.load"
for path in "${ORDER[@]}"; do
  rel="${path%.gz}"
  src="$KROOT/lib/modules/$KVER/$path"
  dst="$ROOT/lib/modules/$KVER/$rel"
  mkdir -p "$(dirname "$dst")"
  if [ "${path##*.}" = "gz" ]; then gunzip -c "$src" > "$dst"; else cp "$src" "$dst"; fi
  echo "/lib/modules/$KVER/$rel" >> "$ROOT/etc/milkos/modules.load"
done

echo "== Install Rust userland into initramfs =="
cp "$STAGE/init" "$ROOT/init"
chmod +x "$ROOT/init"
for b in milkdesk milk-shell milkfs milkdrive milktorrent milkclient; do
  cp "$STAGE/bin/$b" "$ROOT/bin/$b"
  chmod +x "$ROOT/bin/$b"
done
cp "$WORK/bbroot/bin/busybox.static" "$ROOT/bin/busybox"
chmod +x "$ROOT/bin/busybox"
for b in init milkdesk milk-shell milkfs milkdrive milktorrent mktestdisk milkclient milkserv milkwin; do
  if [ -f "$STAGE/$b" ]; then cp "$STAGE/$b" "$OUT/userland/$b"; fi
  if [ -f "$STAGE/bin/$b" ]; then cp "$STAGE/bin/$b" "$OUT/userland/$b"; fi
done
if [ -n "${MILKOS_SERVER:-}" ] || [ -n "${MILKOS_TOKEN:-}" ]; then
  {
    echo "server=${MILKOS_SERVER:-}"
    echo "token=${MILKOS_TOKEN:-}"
    echo "name=${MILKOS_CLIENT_NAME:-milkos-client}"
  } > "$ROOT/etc/milkos/client.conf"
  echo "Cloud client defaults written to /etc/milkos/client.conf"
fi

cat > "$ROOT/etc/motd" <<'EOF'
Welcome to MILKOS beta 0.1.0
This desktop runs on a real Linux kernel with a Rust userland.
MilkFS and MILKDRIVE are beta storage components.
EOF
"$STAGE/bin/milktorrent" create "$ROOT/etc/motd" http://127.0.0.1:6969/announce "$ROOT/etc/milkos/demo.torrent" 2048

echo "== Pack initramfs =="
( cd "$ROOT" && find . -print0 | cpio --null -o --format=newc 2>/dev/null | gzip -9 ) > "$OUT/initramfs.cpio.gz"
ls -l "$OUT/initramfs.cpio.gz" "$OUT/vmlinuz-virt"

if command -v grub-mkrescue >/dev/null 2>&1; then
  ISO="$WORK/iso"
  rm -rf "$ISO"
  mkdir -p "$ISO/boot/grub"
  cp "$OUT/vmlinuz-virt" "$ISO/boot/vmlinuz-virt"
  cp "$OUT/initramfs.cpio.gz" "$ISO/boot/initramfs.cpio.gz"
  cat > "$ISO/boot/grub/grub.cfg" <<'EOF'
set timeout=8
set default=0
insmod reboot
menuentry "Start MILKOS beta 0.1.0" {
    linux /boot/vmlinuz-virt console=tty0 console=ttyS0 rdinit=/init milkos.mode=desktop
    initrd /boot/initramfs.cpio.gz
}
menuentry "Start MILKOS Cloud Client (connect to cloud desktop)" {
    linux /boot/vmlinuz-virt console=tty0 console=ttyS0 rdinit=/init milkos.mode=client
    initrd /boot/initramfs.cpio.gz
}
menuentry "Start MILKOS (text shell)" {
    linux /boot/vmlinuz-virt console=ttyS0 rdinit=/init milkos.mode=shell
    initrd /boot/initramfs.cpio.gz
}
menuentry "MILKOS self-test (uses attached test drive only)" {
    linux /boot/vmlinuz-virt console=ttyS0 rdinit=/init milkos.mode=test milkos.disk=/dev/vda
    initrd /boot/initramfs.cpio.gz
}
menuentry "Start Windows or another installed system" {
    exit
}
menuentry "Restart" {
    reboot
}
EOF
  echo "== Build GRUB ISO =="
  grub-mkrescue -o "$OUT/milkos-beta.iso" "$ISO" --volid MILKOS_BETA > "$OUT/grub-mkrescue.log" 2>&1 || { cat "$OUT/grub-mkrescue.log"; exit 1; }
  ls -l "$OUT/milkos-beta.iso"
else
  echo "grub-mkrescue not found: skipping ISO"
fi

echo "== Image build done =="
