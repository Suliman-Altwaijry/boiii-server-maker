<p align="center">
  <img src="assets/branding/banner.png" alt="Boiii Server Maker: host Black Ops III Zombies dedicated servers on Windows" width="100%">
</p>

# Boiii Server Maker

**Set up, host, and manage Black Ops III Zombies dedicated servers on Windows.**

A desktop app for the BOIII client. Pick a map, press **Go public**, and send your friends the invite. The app sets up the server, opens the way in, and starts the server again if it crashes. Up to 8 players, weapon sets and script mods run on the server: friends need only the game, BOIII and the map.

**Version:** 0.51.0 · **Platform:** Windows 10/11 (64-bit) · **License:** [MIT](LICENSE)

[Quick start](#quick-start) · [Going public](#going-public) · [Troubleshooting](#limitations-and-troubleshooting) · [User guide](installer/README.txt) · [Build from source](#build-from-source) · [Contributing](CONTRIBUTING.md)

![The Host page: a public server with five of eight players and their pings, and the buttons Stop server, Play and Copy invite](docs/images/host.png)

| Game rules | Script mods |
| --- | --- |
| [![Game rules page with weapon sets such as Lucky dip, Roulette and Gun game](docs/images/rules.png)](docs/images/rules.png) | [![Mods page with three script mods switched on together](docs/images/mods.png)](docs/images/mods.png) |
| **Event hours** | **Scoreboard** |
| [![Automation page with the event hours: double points and a cheap mystery box from Friday to Sunday](docs/images/events.png)](docs/images/events.png) | [![Scores page with the best finished games, and buttons for the players and for who was here](docs/images/scores.png)](docs/images/scores.png) |

<sub>Pictures of the real window with a test server and made-up players.</sub>

> No game files or BOIII client binaries are included in this repository or installer. Setup uses your own Black Ops III installation and the Steam dedicated server tool. This independent project is not affiliated with Activision, Treyarch, Valve, or the BOIII project.

## Features

| Feature | What you can do |
| --- | --- |
| **One-click public server** | **Go public** starts the server, lets it through the Windows Firewall, opens the router's port (UPnP or NAT-PMP) and copies the invite. It asks before the first change, and says what to do when no way in can be opened. |
| **Keeps running** | Starts the server again when it crashes or stops answering, also with the window closed, and, if you switch on **Start with Windows**, after a reboot. Says what happened when you come back. |
| **5 to 8 players** | More than the game's four, with a script on the server. Players need no mod. |
| **Game rules** | Weapon sets, roulette, gun game, mystery box, start round, zombie counter, chat commands, a vote for the next map, a vote against a troublemaker and more, all on the server. |
| **Script mods** | Run several `.gsc` mods together. They work for every player without a download. One Workshop mod can run as well; BOIII offers it to players who join. |
| **Automatic setup** | Finds your Steam libraries, prepares the server files and writes the configuration. On the same drive the server uses the game's own files, so nothing is copied and the disk stays free. On a new PC, the Setup page shows the one step that comes next, with its button. Gets missing server files through Steam or SteamCMD. |
| **Maps** | Pick installed official Zombies maps and subscribed Workshop maps from a gallery with pictures. Play several in rotation, and save map, mod and rules as presets, which you can share as a code. |
| **Players** | See who is in the game, who left and why, kick or ban somebody (also after they have left), and send everybody a message. |
| **In-game menu** | Weapons, camos, perks, GobbleGums, points, power-ups, movement, zombies, rounds and player actions. You choose who may open it. |
| **Save and continue** | Three save slots, and an autosave every round (off until you switch it on): after a crash or a restart of the PC, the players go on from their last round. A new game does not overwrite the one before: the autosaves of the last three games are kept. |
| **Several servers** | More than one at the same time on one PC, each with its own port, settings, scores and window. They share the files of the game. |
| **Scoreboard** | Finished games, and a ranking of the players of all of them. Players see "New record!" in the game when they get further on a map than anybody before; Discord shows the record and the last game. |
| **Automation** | Opening hours, daily restart, a preset for each day, stop when empty, timed messages, a page for your phone, and one Discord message that always shows the state of the server. |
| **Help when it fails** | Names the script, map, file or program that is in the way, and offers the way out. **Copy problem report** collects what a bug report needs, without passwords, addresses and the names of your players. |

Only **Go public** changes the router, only **Go public** and **Let friends in** change the firewall, and only after you agree. **Stop server** closes the router's port again; the firewall rule for `boiii.exe` stays until you remove it. Everything else, including **Check network**, only looks.

## Requirements

- Windows 10 or 11, 64-bit.
- A Steam installation of **Call of Duty: Black Ops III** with Zombies content.
- **Call of Duty: Black Ops III – Unranked Dedicated Server** files; setup can help install these if missing.
- An internet connection for initial downloads. Workshop maps and mods must be installed through Steam.

## Quick start

**Install:** download `BoiiiServerMakerSetup.exe` from the [Releases](https://github.com/Suliman-Altwaijry/boiii-server-maker/releases) page and run it. It needs no administrator rights. It is not code-signed, so Windows SmartScreen may show a warning. If there is no release yet, [build from source](#build-from-source).

**Host for friends on the internet:**

1. Open **Boiii Server Maker** and choose a map on the **Host** page.
2. Press **Go public** and answer its question. The first time also prepares the server folder: a matter of seconds if it is on the same drive as the game, else a few minutes. If the free server files (about 5 GB) are missing, the app gets them through Steam first.
3. Send your friends the invite, which is in the clipboard now. At the game's main menu they open the console with `~` (the key under Esc, whatever your keyboard prints on it), paste it with **Ctrl+V** and press **Enter**.
4. Press **Play** to join on this PC the same way.

**Host at home only:** press **Start server** instead, wait for **Running**, and use **Copy invite**.

See the [complete user guide](installer/README.txt) for setup, controls, and troubleshooting.

### Going public

**Go public** takes these steps, after asking once:

1. Prepares and starts the server, like **Start server**. If the UDP port is taken, it uses the next free one.
2. Adds a Windows Firewall rule for `boiii.exe` (inbound, UDP). Windows asks for administrator permission; only Windows' own `netsh` command runs with it.
3. Asks your router to forward the port, with UPnP or NAT-PMP. The router drops it by itself after some time (a week with most, two hours with some), and this program asks again in time. **Stop server** closes it straight away.
4. Finds your public address, tries it, and copies the invite.

**If no way in can be opened,** the server still runs for your home network and the app says why: UPnP and NAT-PMP are off, the router refused, or your provider shares one public address between customers (carrier-grade NAT, common on 4G/5G). In the last case no program can open a port; use a UDP tunnel such as playit.gg, which is free: the Friends page (or `bsm tunnel`) shows how in three steps, and the app tries it every minute and tells you when it does not lead to the server. Or use a VPN that your friends are in too: with Radmin VPN, Hamachi or ZeroTier running, the invite has your address there by itself. A VPN that takes this PC to the internet (NordVPN and the like) is in the way of **Go public**: the app names it, and you switch it off. If you switch one on while the server is public, a notification says that friends cannot get in any more. If you forwarded the port in your router yourself, switch on **I opened the port myself** on the Friends page (or `--forwarded on`) and press **Go public** as well: the app then asks the router nothing, and follows a public address that changes.

**While the server runs,** the app

- starts it again when it crashes or stops answering, and tells you so. With **Autosave every round** on, the players go on from the last round. If it keeps crashing, it runs without the mod menu, the game rules, the room for more than 4 players and the script mods until you press **Use it again**;
- keeps the PC awake while it is public, or while somebody is playing;
- notices when it lags, and says why: a program that fills the processor, the Wi-Fi, your line, or one player's own connection;
- lets the server go before the game you play on the same PC, so your friends do not lag when the processor is busy (**The server goes first** on the Automation page);
- asks for the port again every 10 minutes, and as soon as the network is back (a router forgets it when it restarts);
- says when your internet address has changed and friends need a new invite.

**You can close the window.** It asks whether the server shall go on. If so, a small program without a window (`bsm.exe`) looks after it until the server is stopped or you open the window again, which then shows what happened meanwhile. From a terminal, `bsm public` starts that program by itself. For a server that you started with `bsm start`, use `bsm watch --background`, or `bsm watch` to see what it does.

**For a server that is always on,** switch on **Start with Windows** on the Host page, or run `bsm autostart on` (off by default). After you sign in to Windows, the server is started again in the background, public if it was public. An icon near the clock shows that it runs; the window opens only if the server does not start, and says why. Windows also restarts by itself for updates: with *Use my sign-in info to automatically finish setting up after an update* (Windows Settings > Accounts > Sign-in options) it signs you in afterwards and locks the PC, so that nobody has to be there. It adds one entry to your account's startup apps; the switch and the uninstaller remove it. If you move the portable version, open it once from its new folder.

**For a server that is there in the evening,** choose **Opening hours** on the Automation page, or run `bsm automation open=18:00-23:30 open_days=mon-fri` (off by default). It opens by itself, public if it was public the last time, and at closing time it stops once nobody is playing. While it is closed, an icon near the clock waits for the next opening, and a sleeping PC is woken up for it if Windows allows that.

**For another game each day,** save a few presets on the Host page and give each day one under **A preset for each day** on the same page, or run `bsm automation week="fri=Gun game | sat,sun=Hard"`. The server turns to it at the daily restart or when it opens, once nobody is playing. A day without a preset keeps the game as it is.

**For a reason to come back,** switch on **Event hours** on the same page, or run `bsm automation event=18:00-24:00 event_days=fri-sun event_gives=points,box` (off by default). In that time everybody gets double points, a mystery box for 10 points, no perk limit, or all of them (`points`, `box`, `perks`). It begins and ends in the running game: nobody is dropped, and players are told, also those who join later. The Discord message shows when the next one is.

**Who can find it:** a public server is shown in BOIII's server list, where everybody in the game can see it. The switch **Show in BOIII's server list** on the Friends page (or `--listed off`) keeps it out, so that only people with your invite join. A server that was only started, or that uses a tunnel, is never announced there.

> **Before you open a server to strangers,** set a password, or choose who may open the mod menu: at first, every player can. Press the key next to a friend in the Players list on the Host page, pick them on the Mod menu page from those who have played here, or use `bsm trust NAME`. They are known by the ID of their game, which BOIII checks when they join, so nobody gets in with a copied name. That counts at once, also while the server runs. (A name you only type goes by the name, and anybody can take it.) If the password goes away while the server is public, the app warns you, and **Set a password** puts one into the running game.

The server's remote console gets a new random password at every start, known only to this PC. To use your own admin tool, put `set rcon_password "..."` into `servermaker_custom.cfg`; the app then uses the same one.

### More players, game rules and mods

All of this happens on the server, so nobody who joins has to install anything:

- **Room for 5 to 8 players** (Host page). Players 5 to 8 look like one of the map's four characters, and their points are shown in a line of their own, because the game's own display has four places. Parts of the original maps are made for exactly four, so they are adapted while there is room for more: the teleporter of Kino der Toten, the way to Pack-a-Punch on Shangri-La (four players on the stones are enough), the lander of Ascension, and the teleporters and fights of the newer maps. On The Giant, a teleporter takes four players at a time. Workshop maps can have limits of their own.
- **Change the rules while you play.** The window names what is not in the running game yet. **Use now** (or `bsm apply`, or the button on the phone's page) takes over the name, the password, the start options, the mod menu and the game rules, and nobody is dropped. A new weapon set is in everybody's hands at once; starting points and perks are for who joins from then on. Another map, a mod or more room for players still need a restart. The first game rule needs one too if neither the mod menu nor another rule was on when the server started.
- **When a friend's game crashes,** they come back with 500 points and a pistol. Switch on **Give back what they had** on the Game rules page (or `bsm rules give_back=on`), and who joins the same game again has their points, weapons and perks. Who had died gets the points only, as always.
- **Game rules.** Weapon sets use the weapons of the map that is played. New weapon models are files that every player needs, so they only come with a Workshop mod.
- **Script mods** (Mods page). Drop `.gsc` files, folders or `.zip` archives on the window. Mods with their own folders (`custom_scripts\zm\...`, `scripts\...`) keep them. All that are switched on run together; when two of them change the same function, or a script needs a file that is not there, the page says so. If a mistake in a script ends the map, the window names the mod and offers **Switch it off and restart**. A public server does not wait for you: it leaves out the broken part, starts again, and offers **Use it again**. A script can do everything the server can, so only add scripts from people you trust.

A Workshop mod is different: the game loads one at a time, and two cannot be merged. Players who join are offered the download by BOIII, which then switches it on.

### Your phone

While you play, the PC shows the game. Switch on **A page for your phone** on the **Automation** page (or run `bsm phone on`) and scan the code with the phone's camera. The page shows who is playing, sends a message into the game, removes or bans a player (and lets them back in), changes the map and the game rules, plays one of your presets, restarts, stops and starts the server, and has the invite to copy. It also says why when nobody can join, and what happened lately: a crash, a script that was left out, or something that needs you at the PC. When it lags, **Why does it lag?** on it finds out the reason while you stay in the game. With "Add to Home Screen" in the phone's browser it gets an icon like an app.

- It is off until you switch it on, and works in your home network only: no port is opened on the router. Windows asks once, because its firewall has to let devices from your own network reach the page (TCP port 27080). The rule is called "Boiii Server Maker: page for the phone" and stays when you switch the page off; nothing answers there then.
- Whoever has the link and is in your home network can do what you can do on the page. **New link** (or `bsm phone new`) makes the old one worthless.
- The connection is plain HTTP, as with most devices at home: somebody who listens in the same network could read along. Orders are signed with the key in the link, which is never sent, so listening is not enough to give any. Use it in a network you trust, not in a shared one.
- The page stays when you close the window, also while the server is stopped: then an icon near the clock shows that this PC waits for your phone ("Quit" there ends it). A PC that sleeps or is switched off cannot be reached.
- A server that was open to the internet is open again when you start it from the phone.

### Discord

On the **Automation** page (or with `bsm automation discord=...`), paste the address of a webhook (Discord: Edit Channel > Integrations > Webhooks). The app writes one message into that channel and keeps it up to date: online or offline, map, players, the record on the map and how the last game went. How to join is only shown if you switch it on, since it includes the password. **Call the others when somebody starts playing** (off by default) adds a short message when the first player comes to an empty server, at most once an hour; the one before is deleted. The address stays in your settings on this PC and is left out of problem reports.

### Command line

Run these commands from the installed application folder in PowerShell:

```powershell
.\bsm.exe status                                    # what was found, and whether the server runs
.\bsm.exe maps                                      # maps this PC can host
.\bsm.exe setup --map zm_zod --port 27017           # prepare the server
.\bsm.exe start --wait 180                          # start it, for home
.\bsm.exe public                                    # start it, open to the internet, and look after it
.\bsm.exe firewall                                  # let friends at home through the Windows Firewall
.\bsm.exe join                                      # the invite, and help if a friend cannot get in
.\bsm.exe watch --background                        # start it again after a crash, without a window
.\bsm.exe autostart on                              # start it again after a restart of Windows
.\bsm.exe players                                   # who is in the game
.\bsm.exe rules weapon_set=gungame counter=on       # game rules
.\bsm.exe rules map_vote=on                          # players vote for the next map: !map
.\bsm.exe rules kick_vote=on                         # players can vote somebody out: !kick NAME
.\bsm.exe preset save Gun game night                 # keep the map, mods, rules and cheats of now
.\bsm.exe preset code Gun game night                 # one line of text; elsewhere: bsm preset add CODE
.\bsm.exe scripts add C:\Downloads\mymod.zip        # add a script mod
.\bsm.exe apply                                      # use changed settings in the running game, no restart
.\bsm.exe automation restart=5 stop_when_empty=60    # daily restart, stop when nobody plays
.\bsm.exe automation open=18:00-23:30 open_days=mon-fri  # opening hours
.\bsm.exe automation event=18:00-24:00 event_days=fri-sun event_gives=points,box  # an event every weekend
.\bsm.exe start --continue 1                        # go on from saved game 1
.\bsm.exe log --follow                              # what the server says
.\bsm.exe backup D:\                                # settings, scores, saved games, bans and mods in one file
.\bsm.exe servers add Modded                        # another server on this PC, with its own port
.\bsm.exe start --server Modded                     # any command can be for that one
.\bsm.exe report                                    # what a bug report needs
.\bsm.exe stop
.\bsm.exe help                                      # everything else
```

### Several servers on one PC

Setup page, "Several servers on this PC": write a name and press **Add server**, or `bsm servers add NAME`. The new one begins with the settings, bans and script mods of the server you add it from, and is on its own from then on: port (the next free one, UDP `27018` at first), map, rules, scores, saved games, phone page, start with Windows. Each has a window of its own; the list at the top left of the window shows which ones run and opens the others. They can run at the same time, as far as the PC has the memory and the processor for it; when a server runs that uses more memory than is still free, the window asks before it starts another. Started together, they start one after the other, about ten seconds apart. The files of the game are shared where both folders are on the same drive.

In a terminal, every command is for the first server, or for another one with `--server NAME`. **Go public** opens the port of the server it is pressed for. A tunnel leads to one port, so each server needs its own; the same goes for the Discord message, so a new server begins without both. A removed server leaves a backup of its settings, scores and saved games in the `backups` folder; to get it back, add a server with that name and restore the backup there.

### Data and portable mode

Settings, logs, scores, and the default server folder live in `%LOCALAPPDATA%\BoiiiServerMaker`, those of further servers in `servers\NAME` there. What the server itself says is on the Log page under **Server**, in `bsm log --follow` (what happened in the background: `bsm log --background`), and in the newest `logs\server-*.log`; `server-output.exe` starts the server and writes it there. BOIII's own crash reports are in `%LOCALAPPDATA%\boiii\minidumps`; at a start, all but the ten newest about the server are deleted.

Moving to a new PC, or installing Windows again? "Save a backup" on the Setup page (or `bsm backup`) puts the settings, presets, scores, saved games, bans and script mods into one `.zip`; "Restore a backup" (or `bsm restore FILE`) takes them back, and first saves what was there. The game and the server files come from Steam. With several servers, the backup of the first one has all of them in it; `bsm --server NAME backup` saves only that one. The file has your server's password and the address of your Discord webhook in it, so do not send it to anybody.

Changed something by mistake? The Setup page lists the last 30 changes with **Undo** next to each; `bsm changes` does the same in a terminal. The list is in `settings-changes.json`, with old passwords in it like in `settings.json`, so do not send that file to anybody.

You can edit `settings.json` there by hand, also while the window is open. If it cannot be read afterwards, the app says in which line, and goes on with the settings from before.

For portable mode, create an empty `portable.txt` beside the executables. The app then uses a `data` folder beside them. Set `BSM_DATA_DIR` to override either location, including for isolated testing.

SteamCMD sign-in takes place in its own window. The app requests the account name; passwords and Steam Guard approval are handled by SteamCMD.

## Limitations and troubleshooting

- **Does everything work in your game?** Start the server, join it, and press **Test the running server** on the Setup page (or `bsm test`). In ten seconds it shows whether changes reach the game at once, the scripts run, games can be saved and players are known by their ID, and what it means if not.
- **A friend cannot get in:** the Friends page has a card for that, and so has `bsm join`. Look for the words that BOIII shows your friend ("No response", "Missing DLC map", "Invalid sub-protocol" and others); it says what to do about them on your server. Every map except Shadows of Evil needs an add-on (DLC) of the game or a Workshop download, and BOIII lets nobody in without it. **Copy a message for friends** lists what they need. While your server is public and in BOIII's server list, the message also says how to join from the server browser, without the console.
- **New versions of Workshop maps:** a player with a newer version than the server cannot join. The app says when a map or mod is out of date. Once Steam has updated it on this PC, the server restarts with it when nobody is playing, or press **Restart now**.
- **Workshop rotation:** a known BOIII 3.0.0 issue can crash the dedicated server when leaving a Workshop map. For rotations containing Workshop maps, the app restarts the server on the next map, also when you closed the window and let it go on. Players rejoin with the same invite. Official-only rotations use the game's rotation system.
- **Save coverage:** saves restore the round, power, and supported player state, including points, weapons, ammo, attachments, and perks. Doors, buildables, Easter egg progress, GobbleGums, shields, and other equipment are not saved. Each player gets their own things back by the ID of their game, also with a new name; a save from an older version goes by the name.
- **Network access:** the default server port is UDP `27017`; the local game uses another free port. If the game or another program has the server's port already, the server takes the next free one, and the invite shows it. Only with a tunnel or a port that you opened in the router yourself does it keep its port and tell you which program to close. Friends need a reachable LAN, VPN, or public/tunnel address. **Go public** opens the way in where the router allows it. If your connection uses carrier-grade NAT, use a VPN or UDP tunnel.
- **Menu controls:** action buttons, controller D-pad, and keys 1–4 are supported. Arrow keys require a one-time bind, available from the Mod menu page.
- **More than 4 players, game rules, script mods:** the scripts were checked with the parser from BOIII's script compiler, but have not run in the game yet. Workshop maps with scripts of their own may behave differently.
- **"No map" or "Crashed" at the top of the window:** the server runs, but nobody can join. The notice below says why, as far as BOIII says it: a mistake in a script, a crash, too much for the game (a big map with many mods), or a damaged file. Its buttons are the way out.
- **It stays at "Starting", or "The server closed by itself":** the notice shows what BOIII warns about, for example a map or a file that is missing. "Repair files" stops the server and replaces what is damaged or missing. A large Workshop map can take some minutes on a slow PC.
- **It lags:** when it does so for a while, the app notices it by itself and says why on the Host page, on your phone's page and on the Log page. You can also press **Why does it lag?** below the players on the Host page or on your phone's page while it does (or run `bsm lag`). For five seconds it looks at the server's answers, the processor and memory of this PC, the way to your router and to the internet, and each player's ping. Then it says what the reason is and what helps. For the way to the internet it pings Cloudflare's 1.1.1.1 during these five seconds, also when it looks by itself; nothing about you or your server is sent.
- **"The server has another password now":** the invite you sent still has the old one and lets nobody in. Press **Copy new invite** and send it again. A password you change while the server runs counts after **Use now** or a restart; until then every invite keeps the one that works.
- **"Your internet address has changed":** many providers give out a new one every day or when the router restarts. The invite you sent leads nowhere then, and neither does the server in your friends' Favorites. Press **Copy new invite** and send it again. A tunnel (Friends page) keeps its address, and with **Also show how to join** on the Automation page, Discord always shows the current one.
- **"The server is at another address in your home now":** the router has given this PC another address. Press **Copy new invite**. To keep it from happening again, give this PC a fixed address in the router's settings (often called DHCP reservation).
- **Was anybody on my server?** Scores page, "Who was here", or `bsm visitors`: who played in the last 30 days, when and for how long. The window and the part in the background write it down, to `visits.json` in the data folder of this PC and nowhere else.
- **The icon near the clock:** While the server runs, the program's icon sits near the clock, with or without a window (Windows may put it behind the small arrow there; drag it out to see it all the time). Its tooltip names the map and how many are playing. Click it to open the window; its menu copies the invite or stops the server. A notification says when somebody joins (Automation page, "Tell me when somebody joins"), when the server crashed and is back, and when it needs you.
- **New versions of BOIII:** BOIII updates itself, but only when it starts. Your friends' copies do that every day, a server that runs for weeks does not, and after some updates the two cannot play together ("Invalid protocol"). So while a server runs, this app looks at BOIII's list of files every six hours, the one that BOIII itself reads at every start. When there is a new version it says so, and starts the server again as soon as nobody is playing.
- **Is the drive full?** Below 1 GB of free space on the drive of the server or of this program's data, the window, `bsm status` and the icon near the clock say so, before the game can no longer save its round.
- **New versions of this app:** the window asks GitHub once a day for the number of the newest release and shows a button when yours is older. If the setup program installed your copy, the button (or `bsm update install`) installs the new version, too: the file comes from this project's release page and is run only if its checksum is the one that GitHub names. A server that is running goes on. GitHub sees your internet address, as every website does. Switch it off on the Setup page under **New versions of this app**; **Look now** there, or `bsm update`, asks at once.
- **Antivirus programs:** some take `boiii.exe` for something bad, because it changes the game while that runs, and block or remove it. The app says so and opens Windows Security for you. Whether you trust the file is your decision; the app downloads it only from [BOIII's release page](https://github.com/Ezz-lol/boiii-free/releases/latest). It does not change your antivirus program, and that can stay on.
- **Folder names in any language:** BOIII itself cannot read letters that are not in the PC's language for older programs. If your Windows account or the server folder has some, the server, "Play" and steamcmd are started through a link with a plain name in `C:\ProgramData\BoiiiServerMaker`. If BOIII ends at once when you open it yourself, try "Play".
- **Files that are shared with the game:** if the server folder is on the same drive as the game, its game files are second names of the files that Steam has, and take no room (in Windows' words, hard links). Explorer still counts them in both folders. Removing the server folder or one of these files leaves the game alone, and the other way round. But do not write over one of them by hand: that changes the file for both. "Share the game's files" on the Setup page switches this off, and "Repair files" then makes copies.
- **Repair:** the quick startup check detects some zero-filled files. Use **Repair files** for a full comparison against the source installation.
- **Keyboard and screen readers:** the Tab key reaches everything in the window, and every control has a name for Narrator and other screen readers.
- **Graphics compatibility:** `BoiiiServerMakerClassic.exe` provides a fallback interface for systems that cannot run the main window.

Opening the port of a real router, a friend joining from outside, more than 4 real players, the menu in the hands of real players, SteamCMD downloads, and broader map/mod compatibility still need validation. See [testing notes](docs/TESTING.md) for recorded coverage and outstanding checks.

## Build from source

Build on Windows with stable Rust using the **MSVC** toolchain (`x86_64-pc-windows-msvc`) and Visual Studio Build Tools with **Desktop development with C++**, including a Windows SDK.

From the repository root:

```powershell
cargo build --release --locked
cargo test --workspace --locked
cargo xtask package
```

Application binaries are written to `target\release`. Packaging builds the shipping binaries separately and creates `dist\BoiiiServerMakerSetup.exe`.

The installer is a Rust executable with an appended ZIP payload; WiX, Inno Setup, and NSIS are not required. Shipping binaries use the static C runtime and have local source paths remapped during packaging.

Installer automation:

```text
BoiiiServerMakerSetup.exe --silent [--dir DIR] [--no-start-menu] [--desktop] [--launch]
uninstall.exe --uninstall --silent
```

The installer also updates the copy that is there, in its own folder and with the shortcuts it has. To move the program, choose another folder in the installer's window; with `--silent --dir DIR` you get a second copy instead. It replaces all files or none, and closes and reopens a window of the old version. A running server is not touched. Uninstalling stops it.

### Repository layout

| Path | Purpose |
| --- | --- |
| `crates/bsm-core` | Steam discovery, server lifecycle, content, networking, saves, scores, and unit tests. |
| `crates/bsm-core/assets` | Scripts for the server: in-game menu, game rules, more players, and the lobby. |
| `assets/icons` | Google's Material Icons font and its license. |
| `assets/branding` | App icon and banner sources (SVG/HTML) with the rendered PNG/ICO files; see `render.py`. |
| `crates/bsm-app` | Main desktop interface (`src/main_window`), classic fallback (`src/classic.rs`), and CLI (`src/cli.rs`). |
| `crates/bsm-setup` | Per-user installer and uninstaller. |
| `xtask` | Release build, installer packaging, version number, release notes, licenses, and a check for known security holes in the packages. |
| `installer/README.txt` | User guide bundled with the installer. |
| `docs` | Testing notes, publishing checklist, and the pictures of this page. |
| `docs/menu-selftest` | Integration helpers for a bot in an actual game server. |

## Contributing

Bug reports, compatibility reports, and focused pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) for development checks and useful report details. For publishing this project, follow the [GitHub publishing checklist](docs/PUBLISHING.md).

## License and acknowledgments

Project code is provided under the [MIT License](LICENSE). The community lobby script in `crates/bsm-core/assets/server_lobby_selector.lua` comes from the BOIII server configuration. The icons are [Material Icons](https://github.com/google/material-design-icons) by Google (Apache License 2.0, `assets/icons/LICENSE.txt`). Router support uses [igd-next](https://github.com/dariusc93/rust-igd) (MIT) and, through it, [attohttpc](https://github.com/sbstp/attohttpc) (MPL-2.0), both unmodified. Game content and third-party software remain the property of their respective owners.
