#!/bin/bash
set -e

echo "Building zellij-smem-plugin..."

rustup target add wasm32-wasip1 2>/dev/null || true

cargo build --release

PLUGIN_DIR="${HOME}/.config/zellij/plugins"
mkdir -p "$PLUGIN_DIR"

cp target/wasm32-wasip1/release/zellij-smem-plugin.wasm "$PLUGIN_DIR/zellij_smem_plugin.wasm"

echo ""
echo "Plugin installed to: $PLUGIN_DIR/zellij_smem_plugin.wasm"
echo ""
echo "Add to your zellij config (session section):"
echo ""
echo '  bind "m" {'
echo '    LaunchOrFocusPlugin "file:~/.config/zellij/plugins/zellij_smem_plugin.wasm" {'
echo '      floating true'
echo '      move_to_focused_tab true'
echo '    }'
echo '    SwitchToMode "normal"'
echo '  }'
echo ""
echo "Then press Ctrl+o, m to open the memory monitor."
