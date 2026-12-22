# Testing notes

Historical validation recorded before the repository cleanup. These results were reported on one Windows 11 PC; they are not a cross-machine compatibility guarantee or a fresh test run.

**Tested**

- 63 unit tests (at the time; see below for the current run).
- Install to a clean folder, setup, start, status, stop and uninstall from the installed copy; a portable copy on another drive running a second server at the same time.
- Starting an official map, a workshop map, and a workshop map together with a mod.
- The mod menu, run on a bot inside the server on three setups (official map, workshop map, map with a mod): every menu opened, every action ran without a script error, every weapon of the map was given, every upgradable weapon was Pack-a-Punched, every power-up was dropped, perks and points changed as expected.
- A map rotation of an official and a workshop map, through two map changes.
- The scoreboard: a finished game was written by the server and shown in the app.
- Repair: after a real power loss it replaced exactly the damaged files.
- Save and continue: points, all perks, the power and two weapons (one Pack-a-Punched with attachments) with their exact ammo were saved, wiped, and restored by Load; and restored again after a full server restart, both by Load from the menu and by Continue on start.
- The game launch next to a running server.
- The fallback to the classic window when the graphics driver was in an error state.

**Go public, tested 22 December 2026 with stand-ins on one PC**

A small program in place of `boiii.exe` and a UPnP router written for the test, both on 127.0.0.1. No real router, firewall or game was involved.

- 126 unit tests, including the router requests against stand-in routers for UPnP and NAT-PMP: open, renew, close, a port that belongs to another device, a router that only knows permanent ports, one that refuses, and none at all.
- `bsm public`: declined, accepted, a second time without a question, and `bsm stop` closing the port.
- `bsm public` and `bsm stop` with a router that only knows NAT-PMP.
- A router behind carrier-grade NAT, and no router: the server keeps running, no invite is handed out, the port is closed again and the message says what to do.
- The main window: the question, the public state, starting a killed server again (going on from the autosave the first time), trying again while another program holds the port, and asking the router again.
- A server that is still there but answers nothing: ended and started again, by the main window and by `bsm watch` (with the limit shortened from 5 minutes to 12 seconds for the trial).
- Setup ended in the middle of copying a 2 GB file, then run again: the copy was whole. The same with a file that version 0.51.0 left damaged.
- The setup program on a real PC, into a folder of its own: a first install, an update while `bsm watch` ran and while the window was open (all files new, the window came back, the server ran on), and uninstalling with the window open and a server running. Its question was read and declined.
- Closing the main window in the middle of a setup: it asks, "Keep it open" lets the copy go on, and "Close anyway" closes it.
- Mistakes put into a trial build on purpose: the care for the server went on after one, the window opened again after another, and the classic window opened after a second one in the window.
- Large logs, with a stand-in server: a game log of 57 MB was put aside at a start and its games were on the scoreboard; a server log of 56 MB was shortened to 5 MB while the server ran, and the server went on writing to it. That the real BOIII server does the same is not tried.
- The problem report, in the window and with `bsm report`: the passwords, the public address and the Windows user name were not in it.
- `bsm watch`: starting a killed server again, standing back while another window looks after the server, and ending by itself after a stop.
- Players: the list, kick, ban (removed again on coming back), allow again and messages, in the window and with `bsm`, against a stand-in that answers like BOIII's source code (`rcon.cpp`, `status.cpp`). A remote console command with an empty or no password was refused.
- The classic window: "Go public" with No and with Yes, the invite, "Stop server" closing the port, starting again without a script that ended the map, and using it again.
- All pages of the main window as Windows' accessibility interface (UI Automation) sees them: every button, switch and input has a name. With the Tab key: past greyed-out buttons, along a page longer than the window, in a question, in the map gallery and back. Narrator itself was not listened to.
- The firewall query on a real Windows 11 PC, and adding the rule once on that PC, whose settings let administrator commands through without a question. The rule had the right program, direction and protocol, and was removed again.

**Go public, not tested**

- A real router, and a player joining from outside. This is the check that matters most.
- The administrator question for the firewall rule, declining it, and replacing a block rule.
- A real reboot with "Start with Windows" on. The startup entry is checked by a unit test in a registry file of its own; what the window does when Windows opens it was run by hand (`--do resume`).
- The player list, kick, ban and messages on a real BOIII server. That the remote console works with a password was seen in the menu self-test.

**More players, game rules, script mods, automation and the new window, tested 22 December 2026 without the game**

- 223 unit tests, among them: what is written into the server folder for each choice and that it goes away again, script mods from files, folders and archives (also harmful ones), mods that change the same thing or need a file that is not there, the kinds of mistakes BOIII reports (written after its source code, not copied from a real server), the daily restart, stop when empty, timed messages, and the Discord message.
- The scripts (menu, rules, more players with its two for single maps) go through the lexer and parser from BOIII's source code without an error. Every function of the game they call is in the decompiled game scripts, except two for weapon spread that ran in a real server before.
- The scripts then ran in a simulator that plays them together with the decompiled scripts of the game (time, players, weapons and buttons are imitated, the graphics and the engine are not): 4, 5 and 8 players with leaving and joining again, the adapted parts of Kino der Toten, Ascension and Shangri-La, every weapon set and rule, every chat command, every entry of the mod menu, saving and loading also with damaged files, and 30 games in which 8 players press buttons at random with the rules switched on. The faults it found are corrected; at the end none of the scripts made an error.
- The scripts for single maps replace functions of the original maps by name; name and number of parameters were compared with the decompiled game scripts. With the stand-in server they appear with 8 players and are gone with 4.
- The window left open, and minimised, beside a running stand-in server: about 1% of one processor core and 180 MB, drawn with DirectX 12 on a laptop with two graphics cards.
- `bsm rules` and `bsm scripts` in a folder of their own, with right and wrong input.
- The Discord message against a local stand-in: written once, then only changed; written again after it was deleted; waiting when told to.
- The window with a stand-in server, in screen captures of all nine pages at the smallest size and larger: choosing a map in the gallery, starting, changing a rule, "Restart now", the console line, the ranking, and a script mistake shown at its mod.
- A stand-in server whose map is ended by a script mod: `bsm start` and `bsm status` name the mod, the line and the reason, a new start replaces the server without a map, and "Switch it off and restart" in the window brings the server back.
- The same with two broken parts at once, a script mod and this program's own menu script: `bsm start --mend` leaves out one after the other and the map comes up. "Go public" (with a stand-in router) ends with an open server and a note about what is left out, `bsm watch` brings a server back within 7 seconds, what Start with Windows runs (`--do resume`) goes on without the room for more than 4 players, and "Leave it out and restart" and "Use it again and restart" in the window do what they say. A part that cannot be left out is tried three times.
- What the server says. BOIII's source (`console.cpp`) sends the output of a server without a window to a console, and the menu self-test had found the script errors there. The stand-in of the trials above wrote to the log file instead, so they did not show that a real server's log stayed empty. Now the stand-in writes to its console, as BOIII does; without the helper its broken scripts were not noticed. With it, the trials with `bsm start --mend`, "Go public", `bsm watch` and Start with Windows were run again and pass. 12,000 lines in three bursts arrive complete and in order (a unit test), and the helper needs 12 MB and no measurable processor time.
- Crashes, with a stand-in that writes what BOIII's source (`exception.cpp`) writes: the process goes on without a map, ends, or ends without a word; with and without a report that names the script. `bsm start --mend` leaves out the named part, or all extras if none is named, and takes that back when it crashes without them too. `bsm watch` tries three times and then without the extras: a server that crashes because of the game rules stays up after 80 seconds, one that always crashes is given up. "Restart without extras" in the window and the question of the classic window bring the server back.
- The "Server" view of the Log page and `bsm log --follow`, with the stand-in: a script mistake, a crash and the next start appear one after another, a command typed there shows its answer, and after 60,000 lines at once it shows the last ones and still takes commands.
- What this program expects of BOIII, compared with BOIII's source code of 18 November 2026; the files that BOIII downloads today are the ones of that source. The stand-in now does what `main.cpp`, `console.cpp` and `file_updater.cpp` do: it ends without its data files, takes the console of the program that started it or opens one with a window, and replaces itself for an update. With it, the version before failed on a PC without BOIII's data, left a console window on the screen, and lost its server when the terminal was closed.
- With that stand-in: the first start and "Go public" without BOIII's data (the 195 files really came from BOIII's website; the whole start took 16 seconds), no console window, a server that outlives the terminal it was started from, an update in the first seconds, one that begins after 14 seconds (in "Go public" and beside `bsm watch`, which did not take it for a crash), and a server that was ended in the middle of an update and started again. The trials with crashes, broken scripts, a server that stops answering, Start with Windows, the classic window, and installing, updating and uninstalling were run again and pass. A server outlives the window that started it, also when that window is ended by force.
- A Workshop map that gets a newer version, with a stand-in that compares the files as BOIII's source (`workshop.cpp`) does: `bsm status`, `bsm watch` and the window say it. After the files were replaced, an empty server came back with them within a minute, and one with a player waited until a minute after the player had left. Steam itself replacing the files was not seen.
- Who is told about the server, with a stand-in that follows BOIII's source (`dedicated/command.cpp`) and writes down what it would send to the server list: nothing for a server that was only started, one message after "Go public", nothing after the switch was turned off, again after it was turned on, and from the first seconds on after a crash and a restart. "Close to the internet" ends it. The real list was not used.
- A port forwarded by hand, with no router answering: "Go public" says what to do, with the switch on it gives the invite, and "Close to the internet" says that the port in the router is still open.
- Errors of the game itself, with a stand-in that writes them as BOIII's source does (`error_help.cpp`, `patches.cpp`): too many scripts (named, and running again without the mod menu), a damaged file (named, not tried again without the extras, repaired from the notice), and one that comes once while `bsm watch` looks after the server (started again). No real game has shown one of them here.
- A taken UDP port, with a stand-in for the server that moves to the next port as BOIII's source does (`network.cpp`), and one for the game that answers like a player's game: the game open before the server, the game taking the port while the server loads, a router set up by hand (it says which program to close), and a crash of a public server whose port the game takes before the restart. In the last one, the stand-in router closed the old port and opened the new one, and the open window showed the new invite. The version before failed the first two.
- A server without a map, with a stand-in that writes BOIII's warnings two seconds after the start, as its source does (`setup_check.cpp`): the window, `bsm start --wait` and `bsm status` show the warning, and "Repair files" stops the server first. A server that closes by itself while it loads or later is told from one that was stopped, and from one that was gone before the window was opened. From one map to the next nothing is shown for a minute. The notice after three minutes was only tested as a unit.
- A user folder with Cyrillic letters on a Windows set to English, with a stand-in that asks Windows for its folders and converts their names as BOIII's source does (`game.cpp`, `script.cpp`). The version before ended with the error 0xE06D7363. Now the server starts, is found and stopped, goes on after BOIII has updated itself, and the game starts with "Play"; a script with such a name is refused by name. A small C++ program had shown before that Windows and the Microsoft runtime behave like that. Only on Windows 11 and not with the real BOIII; steamcmd was not run.
- The setup program with a copy in a folder of its own: an update found it there (in its window and with `--silent`), a move took the open window, the shortcut and all files to the new folder and left a file of the user's own in the old one, and uninstalling a second copy left the newer one alone. "Start with Windows" moved along, also when a program of the old version stayed open; the old folder is then left as it is, and the window says so. The desktop shortcut was not tried.
- `bsm.exe` in a console of its own, as after a double-click: it waits, and Enter opened the window. From a terminal it prints its help as before.
- A server for home whose process was ended from outside while two (made-up) players were on it: started again within seconds by the window, which said so with the time; "Stop server" kept it stopped. The same with a script that ends the map and the classic window: running again without that part, and no question. That the PC stays awake while somebody plays was only tested as a unit: Windows shows such requests to administrators only. `quit` typed on the Log page stopped the server for good.
- The way from a new PC to a running server, with a made-up Steam folder (`BSM_STEAM_DIR`) whose notes were changed by hand as Steam changes them: the window said that Steam is not done yet, noticed within seconds that the files had come (also minimized, and with the old notice still open), lit up in the taskbar, and went on to a running server, once with "Start server" and once with "Go public" and the stand-in router. "Install through Steam" without Steam gave the notice. Not tried: a real Steam download, and the question after steamcmd.
- The invite of a server that is not public: the window (after "Copy invite", on the Friends page and in the Players card) and `bsm join` said that it works at home only, and no longer once the server was public. The wording for Radmin and other VPNs was only tested as a unit.
- A router that went away and came back with another address, with a stand-in router: the window said so once, asked again after a minute, opened the port, and showed the notice with **Copy new invite**, which went away when it was pressed. Losing the network itself, or getting another address at home, was only tested as a unit.
- A log of 51 MB, with a stand-in for a server that BOIII had moved to the next port: it was shortened to 5.5 MB, and `bsm status` still found the server at its port.
- The classic window with a server that closed by itself and with a map that did not come up: the reason was in its log, once each.
- The look for a newer version of this app, with a stand-in website: the window asked once by itself and not again when it was opened a second time that day, nor with the switch off; the button below the menu, "Look now", `bsm update` and `bsm status` said the right thing. GitHub itself was not asked, and there was no release to find yet.
- An antivirus program that takes `boiii.exe`, with a stand-in that deletes the file as soon as it is there: `bsm status`, `bsm start`, `bsm setup` and "Start server" in the window say so, and after the stand-in had ended the next start put the file back. No real scanner took part: its two error numbers (225 and 226) were only tested as a unit, and the button "Open Windows Security" was not pressed.
- "A friend cannot get in?" and the add-on that a map needs: the messages are those of BOIII's client source (`party.cpp`, `auth.cpp`, `workshop.cpp`), and the texts were read in the window and from `bsm join` with a stand-in. No friend was turned away by a real server here, and BOIII's words for a wrong password and a full server come from the game itself and are not quoted.
- Reading a settings file while it is replaced over and over, on a busy PC: the way used before got "not found" for up to 0.3 seconds, about once in 15,000 times, always during the replacing. With the programs taking turns it did not happen again.

**More players, game rules, script mods and automation, not tested**

- Everything that shows in the game: five or more players on one server, the maps that are adapted for them (Kino der Toten, Shangri-La, Ascension, Der Eisendrache, Shadows of Evil, Zetsubou No Shima, Gorod Krovi, Revelations), weapon sets, roulette, gun game, the mystery box, chat commands, removing players who are away, and the new entries of the mod menu. The menu's older entries ran in a real server before; this version has only run in the simulator.
- A real script mod by somebody else in a real server, a real server whose map was ended by a script, a real crash, the output of a real server in the log, a real update of BOIII while it runs as a server, and the switches for tunnels and workshop maps.
- The message in a real Discord channel.
- The window with a basic display driver, in a virtual machine or over Remote Desktop. DirectX 12 should draw it there; on the test PC it ran on a real graphics card.
- Dropping files on the window with the mouse. The import behind it was tried with `bsm scripts add`.

**Not tested**

- A second PC.
- The mod menu on a real player's screen: how it looks, the button handling, the arrow keys, and effects that only show in play. Round skipping could not be observed, because the game does not start rounds with only a bot.
- Joining through the pasted command, friends joining from outside, and friends being offered a workshop download.
- The steamcmd download (it needs the account owner to sign in) and the automatic download of `boiii.exe` (a copy was always present).
- A rotation of official maps only.
- Save and continue with real players: matching by name was only exercised with test bots, whose names change on every join. Restoring a round number above 1 and autosave at a new round could not be observed, because rounds do not start with only a bot.
- Gobblegums, shields and other equipment are not saved.
- Other mods and other workshop maps than the ones tried.
- Clicking through the main window by hand; its pages were inspected in screen captures and its actions run through `--do`.


