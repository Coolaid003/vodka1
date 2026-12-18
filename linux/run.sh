#!/usr/bin/env bash
set -euo pipefail
# shellcheck source=linux/common.sh
source "$(dirname -- "${BASH_SOURCE[0]}")/common.sh"

mode=play
prepare_mode=
print_env=0
game=
game_dir=
while (($#)); do
    case $1 in
        --dry-run|--config|--prepare|--prepare-shaders|--translate)
            [[ $mode == play ]] || die 'Choose only one of --dry-run, --config or --prepare.'
            mode=${1#--}
            if [[ $mode == prepare ]]; then
                shift
                case ${1:-} in
                    full|balanced|fast) prepare_mode=$1 ;;
                    *) die '--prepare requires full, balanced or fast.' ;;
                esac
            fi ;;
        --print-env) print_env=1 ;;
        -h|--help)
            echo 'Usage: bash linux/run.sh [--print-env] [--dry-run] GAME_EXE_OR_DIR [-- vodka run options...]'
            echo '       bash linux/run.sh [--print-env] --prepare full|balanced|fast GAME_EXE_OR_DIR'
            echo '       bash linux/run.sh [--print-env] --config'
            echo '       bash linux/run.sh [--print-env] --prepare-shaders|--translate GAME_DIR [-- options...]'
            echo 'Preparation scans the game directory without starting gameplay.'
            echo 'Only --print-env skips Wine/Proton. --dry-run loads the title and stops after import binding.'
            exit 0 ;;
        --)
            [[ $mode != prepare ]] || die '--prepare takes no additional arguments.'
            shift; break ;;
        -*) die "Unknown option $1. Put vodka run options after --." ;;
        *) [[ -z $game ]] || die 'Pass one game path.'; game=$1 ;;
    esac
    shift
done

if [[ $mode == config ]]; then
    [[ -z $game && $# == 0 ]] || die '--config takes no game path or additional arguments.'
    args=(config)
else
    game=${game:-${LARP_GAME_EXE:-}}
    [[ -n $game ]] || die 'Pass the game executable or folder, or set LARP_GAME_EXE.'
    [[ $game != *$'\r'* && $game != *$'\n'* ]] || die 'Invalid game path.'
    if [[ $mode == prepare-shaders || $mode == translate ]]; then
        [[ $game == /* ]] || die 'Use an absolute Linux path for the game.'
    fi
    if [[ -d $game ]]; then
        [[ -f $game/game_scarlett_master.exe ]] || game=$game/game
        game=$game/game_scarlett_master.exe
    fi
    [[ -f $game && -r $game ]] || die "Game executable missing or unreadable: $game"
    [[ ${game,,} == *.exe ]] || die 'Choose the game executable (.exe) or its folder.'
    game=$(linux_path "$game")
    game_dir=$(dirname -- "$game")
    export LARP_GAME_DIR
    LARP_GAME_DIR=$(wine_path "$game_dir")
    if [[ $mode == prepare-shaders || $mode == translate ]]; then
        args=("$mode" "$LARP_GAME_DIR" "$@")
    elif [[ $mode == prepare ]]; then
        # Scan the same directory the Windows launcher uses, including archives
        # alongside the executable, even when passed a parent or the file itself.
        args=(prepare-shaders "$(wine_path "$game_dir")" --prepare-mode "$prepare_mode")
    else
        # Only the wrapper controls execution. The second separator belongs to
        # clap and everything beyond it is a literal argument for the title.
        for arg in "$@"; do
            [[ $arg != -- ]] || break
            [[ $arg != --execute && $arg != --execute=* ]] || die 'Do not forward --execute. Omit --dry-run to play.'
        done
        args=(run "$(wine_path "$game")")
        if [[ $mode == play ]]; then args+=(--execute); fi
        args+=("$@")
    fi
fi

preflight
export LARP_DATA_DIR LARP_CACHE_DIR LARP_SHADER_REPLACE
LARP_DATA_DIR=$(wine_path "$data")
LARP_CACHE_DIR=$(wine_path "$cache")
LARP_SHADER_REPLACE=$(wine_path "$shaders")
# Some Proton builds lose the Windows process's stderr. An explicitly
# empty override disables the extra log, including under Proton.
if [[ $runner == proton ]]; then
    export LARP_LOG_FILE=${LARP_LOG_FILE-"$cache/last-run.log"}
fi
# Check before linux_path resolves links. A redirected log must not
# truncate an unrelated file or block launch on a pipe.
if [[ ${LARP_LOG_FILE:-} == /* && ( -L $LARP_LOG_FILE || ( -e $LARP_LOG_FILE && ! -f $LARP_LOG_FILE ) ) ]]; then
    printf 'Skipping non-regular VODKA log: %s\n' "$LARP_LOG_FILE" >&2
    export LARP_LOG_FILE=
fi
if ((!print_env)) && [[ -n ${LARP_LOG_FILE:-} ]]; then
    printf 'VODKA log: %s\n' "$LARP_LOG_FILE" >&2
fi
# Match the desktop launcher's FSR search order for direct and legacy launches.
# An explicit override (including an empty value) always wins.
if [[ ! -v LARP_FSR_PATH ]]; then
    fsr_loader=amd_fidelityfx_loader_dx12.dll
    if [[ -f $bin/fsr/$fsr_loader ]]; then
        export LARP_FSR_PATH="$bin/fsr"
    elif [[ -n $game_dir && -f $game_dir/bin/fsr/$fsr_loader ]]; then
        export LARP_FSR_PATH="$game_dir/bin/fsr"
    fi
fi
# Explicit optional runtime folders, bindings and logs use Windows paths
# inside the CLI. Keep already translated Windows overrides intact.
extra_paths=()
for key in LARP_FSR_PATH LARP_DLSS_PATH LARP_DLSS_INT8_DIR LARP_STREAMLINE_DIR LARP_XESS_PATH LARP_SDL_PATH LARP_MODS_DIR LARP_MNK_BINDINGS LARP_MFG_UNLOCKER LARP_LOG_FILE; do
    value=${!key:-}
    [[ -n $value ]] || continue
    [[ $value != *$'\n'* && $value != *$'\r'* ]] || die "Invalid path for $key"
    case $value in
        [a-zA-Z]:[\\/]*|\\\\*) continue ;;
        /*) ;;
        *) die "Use an absolute Linux or Windows path for $key." ;;
    esac
    path=$(linux_path "$value")
    if [[ $key == LARP_MNK_BINDINGS || $key == LARP_MFG_UNLOCKER || $key == LARP_LOG_FILE ]]; then
        extra_paths+=("$(dirname -- "$path")")
    else
        extra_paths+=("$path")
    fi
    mapped=$(wine_path "$path")
    export "$key=$mapped"
done
export VKD3D_CONFIG=${VKD3D_CONFIG-pipeline_library_app_cache}

# Pin the blob directory name so consecutive runs reuse the same folder.
# "pin" = compute once at device creation, then reuse that hash forever.
export VODKA_HOST_HASH=${VODKA_HOST_HASH-pin}

# Audio routing: ensure the game uses the KDE Plasma desktop audio device
# via PipeWire's PulseAudio compatibility layer.
# PULSE_SERVER      — points Wine to the PipeWire socket (CRITICAL — was unset)
# XDG_RUNTIME_DIR   — needed for PipeWire to find the user session socket
# AUDIODRIVER=pulse — explicit PulseAudio driver (routes to current sink)
# PULSE_LATENCY_MSEC=60 — higher latency reduces audio crackle on AMD
# WINEpulse_driver=pipe — forces PipeWire as the PulseAudio backend
# PIPEWIRE_AUDIO=1  — Wine uses PipeWire's libpipewire-module-pulse.so
export PULSE_SERVER=${PULSE_SERVER:-/run/user/$(id -u)/pulse/native}
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
export PIPEWIRE_AUDIO=${PIPEWIRE_AUDIO:-1}
export AUDIODRIVER=${AUDIODRIVER:-pulse}
export PULSE_LATENCY_MSEC=${PULSE_LATENCY_MSEC:-60}
export WINEpulse_driver=${WINEpulse_driver:-pipe}

# GPU frame rate optimization (opt-out, works on all GPUs):
# LARP_FRAME_RATE=60 — safety cap (uncap users may set LARP_FRAME_RATE=0)
# LARP_SUBMIT_AHEAD=1 — FIFO submission worker (reduces CPU overhead)
# LARP_DEFER_LISTS=auto — defer command list translation to larp threads
export LARP_FRAME_RATE=${LARP_FRAME_RATE:-60}
export LARP_SUBMIT_AHEAD=${LARP_SUBMIT_AHEAD:-1}
export LARP_DEFER_LISTS=${LARP_DEFER_LISTS:-auto}

if [[ $runner == proton ]]; then
    export STEAM_COMPAT_INSTALL_PATH=${STEAM_COMPAT_INSTALL_PATH:-$bin}
    expose_paths "$bin" "$shaders" "$data" "$cache" "$WINEPREFIX" "${extra_paths[@]}"
    if [[ -n $game_dir ]]; then expose_paths "$game_dir"; fi
else
    export WINEDLLOVERRIDES="${WINEDLLOVERRIDES:+$WINEDLLOVERRIDES;}d3d12,d3d12core,dxgi=n"
fi
export WINEDLLOVERRIDES="${WINEDLLOVERRIDES:+$WINEDLLOVERRIDES;}d3dcompiler_47=n"
# Let the app-directory xinput1_4.dll (VISE proxy) win over Wine's builtin,
# falling back to the builtin when no proxy is installed.
export WINEDLLOVERRIDES="${WINEDLLOVERRIDES:+$WINEDLLOVERRIDES;}xinput1_4=n,b"
# LARP_IN_WORLD_PIPELINE_WORKERS is not set here: the core default applies,
# and a per-run export reaches the child through the inherited environment.
# Pass a Windows path to avoid GE-Proton routing the CLI via a GUI shim
# which loses stdout and the process exit status.
cmd=("$command_path" "$(wine_path "$bin/vodka.exe")" "${args[@]}")
if ((print_env)); then
    printf 'Runner=%s\nWINEPREFIX=%s\nLARP_DATA_DIR=%s\nLARP_CACHE_DIR=%s\nLARP_SHADER_REPLACE=%s\n' \
        "$runner" "$WINEPREFIX" "$LARP_DATA_DIR" "$LARP_CACHE_DIR" "$LARP_SHADER_REPLACE"
    if [[ $runner == proton ]]; then printf 'PROTONPATH=%s\n' "$PROTONPATH"; fi
    if [[ -n ${LARP_LOG_FILE:-} ]]; then printf 'LARP_LOG_FILE=%s\n' "$LARP_LOG_FILE"; fi
    if [[ -n ${LARP_FSR_PATH:-} ]]; then printf 'LARP_FSR_PATH=%s\n' "$LARP_FSR_PATH"; fi
    printf '%q ' "${cmd[@]}"
    printf '\n'
    exit 0
fi
mkdir -p -- "$data" "$cache" "$WINEPREFIX"
# Launch record: which binary ran, under which environment, with which
# command, and what the child printed and returned. Appended to the game
# cache so launcher and manual runs both leave evidence; the Proton chain
# can swallow the guest's stderr, so the record must be written by the host
# shell before the child starts.
debug_log=$cache/vodka-run.log
if [[ -f $debug_log ]] && (( $(wc -c < "$debug_log") > 1048576 )); then
    mv -f -- "$debug_log" "$debug_log.1"
fi
{
    printf '=== VODKA run record %s mode=%s runner=%s pid=%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$mode" "$runner" "$$"
    printf 'game_dir=%s\n' "${game_dir:-}"
    printf 'bin=%s\nshaders=%s\ndata=%s\ncache=%s\nWINEPREFIX=%s\n' "$bin" "$shaders" "$data" "$cache" "$WINEPREFIX"
    [[ $runner == proton ]] && printf 'PROTONPATH=%s\n' "${PROTONPATH:-}"
    if [[ -n $game ]]; then
        h=$(sha256sum -- "$game" | cut -d' ' -f1) || h=unreadable
        printf 'game exe sha256: %s\n' "$h"
    fi
    printf 'cmd: '
    printf '%q ' "${cmd[@]}"
    printf '\n--- env ---\n'
    env | sort
    printf -- '--- end env ---\n'
} >> "$debug_log" 2>&1 || true
cd -- "$data"
child_log=$cache/vodka-child.log
printf '\n=== child output %s (pid %s) ===\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$$" >> "$child_log" 2>/dev/null || true
set +e
# The child's stderr goes to a temp file, then is appended to the log and
# replayed on the parent's stderr: the launcher's prepare-shaders fallback
# reads the child's stderr for "unrecognized subcommand" from old cores.
child_err=$(mktemp) || exit 1
"${cmd[@]}" 2>"$child_err" | tee -a "$child_log"
rc=${PIPESTATUS[0]}
cat "$child_err" >> "$child_log" 2>/dev/null
cat "$child_err" 1>&2
rm -f -- "$child_err"
printf 'child exited rc=%s at %s\n\n' "$rc" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" >> "$debug_log" 2>&1 || true
exit "$rc"
