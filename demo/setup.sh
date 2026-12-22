# Sourced by demo.tape. Points koketang at a throwaway world so the recording
# never shows or touches your real sessions.

demo=/tmp/koketang-demo
tmux -L koketang-demo kill-server 2>/dev/null
rm -rf "$demo"
mkdir -m 700 "$demo" || return 1
export XDG_CONFIG_HOME="$demo/config"
export XDG_STATE_HOME="$demo/state"
export XDG_DATA_HOME="$demo/data"
export KOKETANG_SOCKET=koketang-demo
export PATH="$PWD/target/release${KKT_DEMO_PATH:+:$KKT_DEMO_PATH}:$PATH"

repo() {
  local dir="$demo/code/$1"
  mkdir -p "$dir"
  git -C "$dir" init -q -b main
  shift
  while [ $# -gt 0 ]; do
    mkdir -p "$(dirname "$dir/$1")"
    printf '%s\n' "$2" >"$dir/$1"
    shift 2
  done
  git -C "$dir" add -A
  git -C "$dir" -c user.name=demo -c user.email=demo@example.com \
    commit -q -m "initial commit"
}

repo pocket-api \
  package.json '{ "name": "pocket-api", "type": "module", "main": "server.js" }' \
  server.js "import { createServer } from 'node:http'

createServer((req, res) => {
  res.end('pocket api')
}).listen(3000)"

repo web \
  index.html '<!doctype html>
<title>pocket</title>
<link rel="stylesheet" href="style.css">
<h1>pocket</h1>' \
  style.css 'body { font-family: system-ui; margin: 2rem; }'

repo pocket-ios \
  README.md '# pocket for iOS' \
  Sources/App.swift 'import SwiftUI

@main
struct PocketApp: App {
  var body: some Scene { WindowGroup { Text("pocket") } }
}'

repo tidy-toml \
  Cargo.toml '[package]
name = "tidy-toml"
version = "0.3.1"
edition = "2024"' \
  src/main.rs 'fn main() {
    println!("tidy");
}'

repo lumen.nvim \
  README.md '# lumen.nvim' \
  lua/lumen/init.lua 'local M = {}

function M.setup(opts) end

return M'

repo dotfiles \
  README.md '# dotfiles' \
  zshrc 'export EDITOR=nvim'

repo blog \
  index.html '<!doctype html>
<title>notes</title>
<link rel="stylesheet" href="style.css">
<h1>notes</h1>' \
  style.css 'body { max-width: 40rem; margin: 2rem auto; }'

mkdir -p "$XDG_STATE_HOME/koketang" "$XDG_CONFIG_HOME/koketang"
project() { printf '{"path":"%s","group":"%s"}' "$demo/code/$1" "$2"; }
printf '{"groups":[{"name":"work"},{"name":"oss"},{"name":"personal"}],"projects":[%s,%s,%s,%s,%s,%s,%s],"sessions":[]}\n' \
  "$(project pocket-api work)" "$(project web work)" "$(project pocket-ios work)" \
  "$(project tidy-toml oss)" "$(project lumen.nvim oss)" \
  "$(project dotfiles personal)" "$(project blog personal)" \
  >"$XDG_STATE_HOME/koketang/state.json"
unset -f project
printf 'monthly_budget = 50\n' >"$XDG_CONFIG_HOME/koketang/config.toml"

demo_cleanup() {
  tmux -L koketang-demo kill-server 2>/dev/null
  rm -rf "$demo"
}
