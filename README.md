# koketang

A terminal UI for running and tracking Claude Code sessions in tmux.

Needs tmux, git and `claude` on your `PATH`.

## Install

```sh
brew install cowboy-bebug/tap/koketang
```

## Usage

Run `koketang` and press `?` for keys.

Press alt-n anywhere, even inside a session, to capture a TODO for later. Press
`t` on a project to see its TODOs, and enter on one to start a session that runs
it.

On macOS, set your terminal's Option key to send Alt (it may be called Meta or
Esc+) so alt-n and alt-j/k reach koketang.
