#!/system/bin/sh
# Read-only Galaxy S22 Exynos 2200 host report. No guest, module, or GPU backend is started.
set -u

section() { printf '\n===== %s =====\n' "$1"; }
prop() { printf '%s=' "$1"; getprop "$1" 2>/dev/null || true; }
read_file() { [ ! -r "$1" ] || { printf '%s: ' "$1"; cat "$1" 2>/dev/null || true; }; }

section identity
prop ro.product.model
prop ro.product.device
prop ro.soc.model
prop ro.board.platform
prop ro.build.version.release
prop ro.build.version.sdk
prop ro.build.fingerprint
printf 'kernel='; uname -a
if command -v su >/dev/null 2>&1; then
  printf 'root_check='; su -c id 2>&1 || true
else
  echo 'root_check=su not found'
fi

section memory
cat /proc/meminfo 2>/dev/null | sed -n '1,8p'
if command -v df >/dev/null 2>&1; then df -h /data 2>/dev/null || true; fi

section drm_and_gpu_identity
sgpu=/sys/devices/platform/16e00000.sgpu
if [ -e "$sgpu" ]; then
  echo "sgpu_platform_path=$sgpu"
  ls -la "$sgpu" 2>&1 | head -n 60
  read_file "$sgpu/uevent"
else
  echo "sgpu_platform_path=$sgpu absent"
fi
read_file /sys/module/sgpu/version
read_file /sys/module/sgpu/srcversion
read_file /sys/module/sgpu/parameters/version
if [ -d /dev/dri ]; then
  ls -l /dev/dri 2>&1 || true
  for node in /sys/class/drm/card[0-9]* /sys/class/drm/renderD*; do
    [ -e "$node" ] || continue
    echo "--- $node"
    read_file "$node/device/uevent"
    if [ -L "$node/device/driver" ]; then ls -l "$node/device/driver" 2>/dev/null || true; fi
    read_file "$node/device/vendor"
    read_file "$node/device/device"
    case "$node" in */card[0-9]*) read_file "$node/status"; read_file "$node/modes" ;; esac
  done
else
  echo '/dev/dri absent'
fi
if [ -d /sys/class/kgsl ]; then ls -l /sys/class/kgsl 2>&1 || true; else echo '/sys/class/kgsl absent'; fi

section dma_buf_and_heaps
for path in /sys/module/udmabuf/parameters/size_limit_mb /sys/module/udmabuf/parameters/list_limit; do read_file "$path"; done
for path in /dev/dma_heap /sys/kernel/dma_heap /sys/kernel/dmabuf/buffers; do
  if [ -d "$path" ]; then
    echo "--- $path"
    ls -la "$path" 2>&1 | head -n 40
  else echo "$path absent"; fi
done

section vulkan
if command -v vulkaninfo >/dev/null 2>&1; then
  echo 'vulkaninfo --summary (read-only capability query; does not change settings)'
  vulkaninfo --summary 2>&1 | head -n 160
else
  echo 'vulkaninfo not installed; Vulkan extensions/features were not queried.'
fi

section display
if command -v dumpsys >/dev/null 2>&1; then
  dumpsys display 2>&1 | head -n 180
else echo 'dumpsys unavailable'; fi

section runtime_selection
echo 'Expected profile selection: hosted XNU; gpu=2d; takeover=false.'
echo 'This report does not stage firmware or start a guest.'
