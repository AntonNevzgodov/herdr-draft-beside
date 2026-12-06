# Sourced by the scripts: the agent on the other side of a draft, as herdr
# names its kind ("claude", "codex"), and its profile in assets/agents.json.
# Read without jq, because the setup screen runs before jq is installed: each
# profile is one line of that file, and its fields are strings or null.

AGENTS_JSON="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/assets/agents.json"

# The agent kind in a herdr agent reply (`agent get`, `agent wait`), whose
# agent object starts with its kind; empty when there is none
agent_kind_of() {
  sed -n 's/.*"agent":{"agent":"\([a-z][a-z0-9_-]*\)".*/\1/p' <<<"$1"
}

# agent_field <kind> <field>: a string field of the kind's profile, or of the
# default profile for a kind without one; empty for null
agent_field() {
  local line=""
  [[ ! "$1" =~ ^[a-z][a-z0-9_-]*$ ]] || line="$(grep -m1 "^[[:space:]]*\"$1\":" "$AGENTS_JSON")"
  [[ -n "$line" ]] || line="$(grep -m1 '^[[:space:]]*"default":' "$AGENTS_JSON")"
  sed -n "s/.*\"$2\": *\"\([^\"]*\)\".*/\1/p" <<<"$line"
}

# Whether the kind has a mascot of its own (its profile's mascot_image_id
# isn't null); fetch-mascot.sh knows where to get it
agent_has_mascot() {
  [[ "$1" =~ ^[a-z][a-z0-9_-]*$ ]] &&
    grep -m1 "^[[:space:]]*\"$1\":" "$AGENTS_JSON" | grep -q '"mascot_image_id": *[0-9]'
}

# The agent's name for messages: its profile's, else the kind capitalised
# ("Gemini"), else "the agent" when the kind is unknown
agent_name() {
  local name
  if [[ ! "$1" =~ ^[a-z][a-z0-9_-]*$ ]]; then
    echo "the agent"
    return
  fi
  name="$(agent_field "$1" name)"
  [[ -n "$name" ]] || name="$(tr '[:lower:]' '[:upper:]' <<<"${1:0:1}")${1:1}"
  echo "$name"
}
