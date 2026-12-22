# Run from the repo root after `cargo build --release`.
#   vhs demo/demo.tape

Output assets/demo.gif

Set Shell "bash"
Set FontSize 14
Set Width 1400
Set Height 720
Set Padding 16
Set FontFamily "Hack Nerd Font Mono"
# Ayu Light, as in alacritty-theme. Its true black keeps the mascot's bowl dark.
Set Theme { "name": "Ayu Light", "background": "#FCFCFC", "foreground": "#5C6166", "selection": "#D1E4F4", "cursor": "#5C6166", "black": "#010101", "red": "#e7666a", "green": "#80ab24", "yellow": "#eba54d", "blue": "#4196df", "magenta": "#9870c3", "cyan": "#51b891", "white": "#c1c1c1", "brightBlack": "#343434", "brightRed": "#ee9295", "brightGreen": "#9fd32f", "brightYellow": "#f0bc7b", "brightBlue": "#6daee6", "brightMagenta": "#b294d2", "brightCyan": "#75c7a8", "brightWhite": "#dbdbdb" }
Set TypingSpeed 60ms

Hide
Type "source demo/setup.sh || exit; clear"
Enter
Sleep 2s
Show

Type "koketang"
Sleep 300ms
Enter
Sleep 3s

Type "j"
Sleep 400ms
Type "n"
Sleep 600ms
Type "health check"
Sleep 400ms
Enter
Sleep 4s
Enter
Sleep 4s
# Accept Claude's folder trust prompt, which defaults to "No, exit" (a
# no-op if it doesn't show).
Down
Sleep 300ms
Enter
Sleep 2s
Type "add a /health endpoint that returns ok"
Sleep 400ms
Enter
Sleep 5s
Ctrl+Q
Sleep 3s

Type "G"
Sleep 600ms
Alt+n
Sleep 800ms
Type "add a dark mode toggle"
Sleep 400ms
Enter
Sleep 1s
Tab
Sleep 2s
Enter
Sleep 1s
Enter
Sleep 3s
Type "q"
Sleep 600ms
Enter
Sleep 3s
Down
Sleep 300ms
Enter
Sleep 2s
Ctrl+Q
Sleep 8s
Screenshot assets/home.png

Type "2"
Sleep 3s
Screenshot assets/dashboard.png

Type "3"
Sleep 3s
Screenshot assets/sessions.png

Type "1"
Sleep 3s

Hide
Type "Q"
Sleep 1s
Type "demo_cleanup"
Enter
Sleep 1s
