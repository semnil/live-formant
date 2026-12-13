#!/bin/sh
# From the source root, with bindgen-cli 0.72.1 and cbindgen 0.29.2 in PATH.
set -eu
kits=${1:-build/kits}
output=$(mktemp -d)
export LIBCLANG_PATH="$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib"
bindgen "$kits/clap/include/clap/clap.h" --allowlist-type 'clap_(plugin|plugin_entry|plugin_descriptor|plugin_factory|host|plugin_audio_ports|plugin_audio_ports_config|plugin_params|plugin_state|plugin_latency|plugin_tail|plugin_gui|host_params|host_gui|event_param_value|event_param_gesture|event_header|plugin_render|host_latency|host_tail|audio_buffer|window|process|plugin_state_context)' \
  --allowlist-var '(CLAP_(PLUGIN_FACTORY_ID|EXT_(AUDIO_PORTS.*|PARAMS|STATE|LATENCY|TAIL|GUI|RENDER)|WINDOW_API.*|AUDIO_PORT.*|PORT_.*|EVENT_.*|PARAM_.*|PROCESS_.*|CORE_EVENT_SPACE_ID|INVALID_ID|VERSION_.*))' \
  --no-layout-tests --no-doc-comments --no-prepend-enum-name --no-derive-debug --use-core --rust-target 1.85 --rust-edition 2024 -o "$output/raw.rs" -- -I"$kits/clap/include" -isysroot "$(xcrun --show-sdk-path)"
rustfmt --edition 2024 "$output/raw.rs"
cbindgen --quiet --config cbindgen.toml --output "$output/live_formant.h" .
diff -u src/clap/raw.rs "$output/raw.rs"
diff -u native/live_formant.h "$output/live_formant.h"
cmp src/clap/LICENSE "$kits/clap/LICENSE"
