# Changelog

## Unreleased

**New**

- **Go public**: one click starts the server, lets it through the Windows Firewall, opens the router's port (UPnP or NAT-PMP) and copies the invite. It asks before the first change, and says why when players on the internet cannot get in. Also `bsm public`, and in the classic window.
- A public server is started again when it crashes or stops answering, from the last autosave when there is one. The router is asked again after it restarted, and the PC stays awake. Needs an open window of this program, or `bsm watch`.
- **Start with Windows** (off by default): the server comes back after a reboot.
- The top of the window says what a running job is doing, and how much of a long copy is done.
- The Host page lists the players: kick, ban, allow again, and a message to everybody. Also `bsm players`, `kick`, `ban`, `unban` and `say`.
- **Copy problem report** on the Log page, and `bsm report`: what a bug report needs, without passwords, account names and internet addresses.

**Safer**

- The server's remote console gets a random password at every start. Before, it had none.
- Settings, scores and bans survive a crash or a full disk while they are written; a damaged file is kept aside.
- A setup that was cut off (window closed, crash, power cut) is finished by the next one. Before, a half-copied game file could pass as complete, and "Setup complete" was shown with a damaged map.
- An update replaces all files or none, also while the program is open: its window is closed and opened again as the new version, and a running server keeps running. Before, an update could stop halfway and leave old and new files side by side.
- Uninstalling stops the server and closes its port on the router. Before, the server ran on unseen.
- A mistake in this program no longer ends the care for a public server: it is shown on the Log page, written to `crash.log` in the data folder, and a window that fails opens again.
- A server can run for weeks: its logs are shortened or put aside at 50 MB, and only what is new in them is read. Before, the whole game log was read every two seconds.
- Closing the window in the middle of a setup, start or "Go public" asks first.
- Setup checks the free space before it copies, and waits for Steam to finish an install.
- A start and a stop from two programs at once no longer leave a server running.

**Fixed**

- Workshop links that point to a folder that is gone are replaced.
- A map chosen by hand wins over a rotation that starts with another map.
- A rotation moves on with the scoreboard switched off, skips a map that does not start or is not on this PC any more, and tries again when no map starts. A map that crashes the server twice gives way to the next one.
- Invites no longer name the address of a virtual adapter (WSL, Hyper-V, VMware, VirtualBox, Docker).
- The status line and the map picture stay inside a narrow window.
- Only the newest 30 server logs are kept.
- A website that stops answering no longer holds up setup or "Go public" for ever.
- A port that another program holds on 127.0.0.1 only counts as taken; before, the server could stay at "loading the map".
- "Check network" no longer tells you to go public when the server is public already.

## 0.51.0

- First public release.
