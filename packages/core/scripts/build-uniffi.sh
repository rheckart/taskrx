#!/usr/bin/env bash
set -euo pipefail

# Build host libtaskrx_core.so (unstripped for UniFFI metadata), generate Kotlin bindings,
# emit a stripped host runtime library, and cross-compile stripped Android ABI .so artifacts
# when an Android NDK and Rust Android targets are available.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CORE_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

PROFILE="${BUILD_PROFILE:-release}"
KOTLIN_OUT_DIR="${KOTLIN_OUT_DIR:-${CORE_DIR}/build/uniffi/kotlin}"
HOST_LIB_OUT_DIR="${HOST_LIB_OUT_DIR:-${CORE_DIR}/build/uniffi/host}"
JNILIBS_OUT_DIR="${JNILIBS_OUT_DIR:-${CORE_DIR}/build/uniffi/jniLibs}"
SKIP_ANDROID="${SKIP_ANDROID:-0}"
ANDROID_MIN_API="${ANDROID_MIN_API:-24}"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug)
      PROFILE="debug"
      shift
      ;;
    --release)
      PROFILE="release"
      shift
      ;;
    --kotlin-out)
      KOTLIN_OUT_DIR="$2"
      shift 2
      ;;
    --host-out)
      HOST_LIB_OUT_DIR="$2"
      shift 2
      ;;
    --jni-out)
      JNILIBS_OUT_DIR="$2"
      shift 2
      ;;
    --skip-android)
      SKIP_ANDROID=1
      shift
      ;;
    *)
      echo "Unknown argument: $1" >&2
      exit 2
      ;;
  esac
done

CARGO_PROFILE_FLAG=()
if [[ "${PROFILE}" == "release" ]]; then
  CARGO_PROFILE_FLAG=(--release)
fi

cd "${CORE_DIR}"

echo "[build-uniffi] Building host library (${PROFILE}, unstripped for UniFFI metadata)..."
cargo build "${CARGO_PROFILE_FLAG[@]}" --lib

HOST_SO_UNSTRIPPED="${CORE_DIR}/target/${PROFILE}/libtaskrx_core.so"
if [[ ! -f "${HOST_SO_UNSTRIPPED}" ]]; then
  echo "Expected host library not found at ${HOST_SO_UNSTRIPPED}" >&2
  exit 1
fi

mkdir -p "${KOTLIN_OUT_DIR}" "${HOST_LIB_OUT_DIR}"

BINDGEN_FORMAT_FLAG=()
if ! command -v ktlint >/dev/null 2>&1; then
  BINDGEN_FORMAT_FLAG=(--no-format)
fi

echo "[build-uniffi] Generating Kotlin UniFFI bindings into ${KOTLIN_OUT_DIR}..."
cargo run --bin uniffi-bindgen -- generate \
  --library "${HOST_SO_UNSTRIPPED}" \
  --language kotlin \
  --out-dir "${KOTLIN_OUT_DIR}" \
  --config "${CORE_DIR}/uniffi.toml" \
  "${BINDGEN_FORMAT_FLAG[@]}"

HOST_SO_RUNTIME="${HOST_LIB_OUT_DIR}/libtaskrx_core.so"
cp -f "${HOST_SO_UNSTRIPPED}" "${HOST_SO_RUNTIME}"
if [[ "${PROFILE}" == "release" ]] && command -v strip >/dev/null 2>&1; then
  strip --strip-unneeded "${HOST_SO_RUNTIME}"
fi
echo "[build-uniffi] Host unstripped metadata lib: ${HOST_SO_UNSTRIPPED}"
echo "[build-uniffi] Host runtime lib: ${HOST_SO_RUNTIME}"

detect_ndk() {
  local candidate
  for candidate in "${ANDROID_NDK_HOME:-}" "${ANDROID_NDK_ROOT:-}"; do
    if [[ -n "${candidate}" && -d "${candidate}/toolchains/llvm/prebuilt" ]]; then
      echo "${candidate}"
      return 0
    fi
  done
  local sdk_root="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-${HOME}/Android/Sdk}}"
  if [[ -d "${sdk_root}/ndk" ]]; then
    local latest
    latest="$(find "${sdk_root}/ndk" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -n 1 || true)"
    if [[ -n "${latest}" && -d "${latest}/toolchains/llvm/prebuilt" ]]; then
      echo "${latest}"
      return 0
    fi
  fi
  return 1
}

if [[ "${SKIP_ANDROID}" -eq 1 ]]; then
  echo "[build-uniffi] Skipping Android ABI builds (--skip-android)."
  exit 0
fi

NDK_DIR="$(detect_ndk || true)"
if [[ -z "${NDK_DIR}" ]]; then
  echo "[build-uniffi] Android NDK not found; skipping Android ABI builds."
  exit 0
fi

PREBUILT_DIR="$(find "${NDK_DIR}/toolchains/llvm/prebuilt" -mindepth 1 -maxdepth 1 -type d | head -n 1 || true)"
if [[ -z "${PREBUILT_DIR}" || ! -d "${PREBUILT_DIR}/bin" ]]; then
  echo "[build-uniffi] Android NDK LLVM bin directory missing under ${NDK_DIR}; skipping."
  exit 0
fi

TOOLCHAIN_BIN="${PREBUILT_DIR}/bin"
LLVM_AR="${TOOLCHAIN_BIN}/llvm-ar"
LLVM_STRIP="${TOOLCHAIN_BIN}/llvm-strip"
INSTALLED_TARGETS="$(rustup target list --installed || true)"

build_android_abi() {
  local abi="$1"
  local rust_target="$2"
  local clang_prefix="$3"

  if ! echo "${INSTALLED_TARGETS}" | grep -qx "${rust_target}"; then
    echo "[build-uniffi] Rust target ${rust_target} not installed; skipping ABI ${abi}."
    return 0
  fi

  local clang="${TOOLCHAIN_BIN}/${clang_prefix}${ANDROID_MIN_API}-clang"
  if [[ ! -x "${clang}" ]]; then
    echo "[build-uniffi] Missing NDK compiler ${clang}; skipping ABI ${abi}."
    return 0
  fi

  local target_lower="${rust_target//-/_}"
  local target_upper
  target_upper="$(echo "${target_lower}" | tr '[:lower:]' '[:upper:]')"

  echo "[build-uniffi] Building Android ABI ${abi} (${rust_target})..."
  env \
    "CC_${target_lower}=${clang}" \
    "AR_${target_lower}=${LLVM_AR}" \
    "CARGO_TARGET_${target_upper}_LINKER=${clang}" \
    cargo build "${CARGO_PROFILE_FLAG[@]}" --lib --target "${rust_target}"

  local built_so="${CORE_DIR}/target/${rust_target}/${PROFILE}/libtaskrx_core.so"
  local dest_dir="${JNILIBS_OUT_DIR}/${abi}"
  mkdir -p "${dest_dir}"
  cp -f "${built_so}" "${dest_dir}/libtaskrx_core.so"
  if [[ "${PROFILE}" == "release" && -x "${LLVM_STRIP}" ]]; then
    "${LLVM_STRIP}" --strip-unneeded "${dest_dir}/libtaskrx_core.so"
  fi
  echo "[build-uniffi] Android ${abi} runtime lib: ${dest_dir}/libtaskrx_core.so"
}

build_android_abi "arm64-v8a" "aarch64-linux-android" "aarch64-linux-android"
build_android_abi "armeabi-v7a" "armv7-linux-androideabi" "armv7a-linux-androideabi"
build_android_abi "x86_64" "x86_64-linux-android" "x86_64-linux-android"
