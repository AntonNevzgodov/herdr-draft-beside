# The plugin manifests: Claude Code's (.claude-plugin, which Codex also reads)
# and the two marketplaces listing it (.claude-plugin, .agents/plugins)

test_both_marketplaces_list_the_plugin_at_the_repo_root() {
  name="$(jq -r .name "$REPO/.claude-plugin/plugin.json")"
  for m in .claude-plugin/marketplace.json .agents/plugins/marketplace.json; do
    eq herdr-draft-beside "$(jq -r .name "$REPO/$m")" "$m marketplace name"
    eq "$name" "$(jq -r '.plugins[0].name' "$REPO/$m")" "$m plugin name"
    eq ./ "$(jq -r '.plugins[0].source | if type == "object" then .path else . end' "$REPO/$m")" "$m source"
  done
}

test_the_editor_has_the_plugins_version() {
  # install.sh downloads the editor released under the plugin's version
  eq "$(jq -r .version "$REPO/.claude-plugin/plugin.json")" \
    "$(sed -n 's/^version = "\(.*\)"/\1/p' "$REPO/editor/Cargo.toml" | head -1)" "editor/Cargo.toml version"
}
