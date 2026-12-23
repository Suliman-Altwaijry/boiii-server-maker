Boiii Server Maker
==================

Hosts a Call of Duty: Black Ops III Zombies server for the BOIII client on
your own Windows PC.

What you need
-------------
- Windows 10 or 11, 64-bit.
- Call of Duty: Black Ops III installed through Steam, with Zombies.
- An internet connection for the first setup.

This program contains no game files. It uses the files of your own Black
Ops III install, the free Steam tool "Call of Duty: Black Ops III - Unranked
Dedicated Server" (Steam app 545990) and the BOIII client (boiii.exe), an
unofficial community program that it copies from your game folder or
downloads from the BOIII project's release page.

How to use it
-------------
1. Start "Boiii Server Maker" (Start Menu) or BoiiiServerMaker.exe.
2. On the Host page press "Choose another map" and click a picture.
3. Press "Start server". The first time this also sets everything up; the
   header then shows Starting and, after up to a minute, Running.
   If something is still missing, the Setup page opens with the next step
   and its button: the game, its Zombies files or the free server files.
   Leave the window open. It lights up in the taskbar when Steam has
   finished, and offers to go on when everything is there.
   Without the Steam client, get the server files with "Download with
   steamcmd": type your Steam login name in the box first; the password is
   typed in steamcmd's own window, never in this program. With the Steam
   mobile app, approve the sign-in on your phone straight away; if it times
   out, choose "Try again".
4. Press "Play" to open the game on this PC. It starts BOIII on a port of
   its own, so it runs next to the server. When the game shows its main
   menu, press ~ (the key under Esc, whatever your keyboard prints on it),
   paste with Ctrl+V and press Enter: the command that joins your server is
   already on the clipboard. (The game cannot be told to join by itself;
   the paste is needed.)
5. Press "Copy invite" and send it to your friends. They paste it into the
   game console (the key under Esc). While the server is public and in
   BOIII's server list, they can also find it by its name in BOIII's server
   browser, under Zombies; "Copy a message for friends" says that too.
6. Press the star to put your server into the game's Favorites list on this
   PC (server browser > Favorites). Close the game first: it reads the list
   when it starts. Press the star again if you change the port.
7. "Stop server" stops it. Closing the window does not stop the server.

Playing with people outside your home
-------------------------------------
Press "Go public" instead of "Start server". It starts the server, lets it
through the Windows Firewall, asks your router to open the port, and copies
the invite. The first time it tells you what it will change and asks; after
that it is one click. Windows also asks for permission for the firewall.

"Stop server" closes the router's port again. While the server is public, this
program keeps the PC awake, asks the router again after the router restarts,
and starts the server again when it crashes or stops answering (with
"Autosave every round" on, from the last round). If it keeps crashing, it
runs without the mod menu, the game rules, the room for more than 4 players
and the script mods, until you press "Use it again".

A server that is not public is started again as well, and the PC stays awake
while somebody is playing on it.

You can close the window: it asks whether the server shall go on. If so, a
small program without a window (bsm.exe) looks after it until the server is
stopped or you open the window again. The Log page then shows what happened
meanwhile.

"Start with Windows" (Host page, off until you switch it on): after a reboot
the server is started again in the background, as soon as you have signed in
to Windows. If it was public, it is public again. An icon near the clock
shows that it runs; the window opens only if the server does not start.
Windows also restarts by itself for updates. It signs you in afterwards and
locks the PC if this is on: Windows Settings > Accounts > Sign-in options,
"Use my sign-in info to automatically finish setting up after an update".
Uninstalling this program takes the entry out of the startup apps. In a
terminal: bsm autostart on

If it says the server is not open to the internet yet:
- "Your router did not answer": switch on UPnP (or NAT-PMP) in the router's
  settings and press "Go public" again. Or forward the UDP port to this PC
  there by hand, switch on "I opened the port myself" (Friends page) and
  press "Go public" again.
- "Your provider shares one address" (common on 4G/5G): no program can open
  a port then. Use a free UDP tunnel such as playit.gg: "Go public through
  a tunnel" (Friends page, or: bsm tunnel) shows how in three steps, and
  you are told when it does not lead to the server. Or use
  Radmin VPN, Hamachi or ZeroTier with friends you know: with one of them
  running, the invite has your address there.

A public server is in BOIII's server list, where everybody in the game can
find it. "Show in BOIII's server list" (Friends page) keeps it out. A server
that is not public, or that uses a tunnel, is never in the list.

Strangers can join a public server without a password. Set a password, or
choose who may open the mod menu: at first, everyone can use every cheat.
See "Who can open it" below. If the password goes away while the server is
public, a yellow notice says so, and "Set a password" puts one into the
running game.

Somebody misbehaves? While the server runs, the Host page lists the players:
"Kick" removes one, "Ban" also removes them whenever they come back ("Allow
again" undoes it). Somebody who has just left has a ban button there, too,
and the Scores page has one for everybody of the last 30 days ("Who was
here"). Below the list you can send a message to everybody in the game.
Someone determined can return as a new player, so a password is the way to
keep strangers out for good.

The firewall rule stays after "Stop server". To remove it: Windows Security >
Firewall > Advanced settings > Inbound Rules > "Boiii Server Maker".

The pages
---------
Host        Who is in the game (while the server runs), the map, server name,
            password, room for players, port, the map rotation, saved games
            and presets. A preset remembers the map, the rotation, the mods,
            the game rules and the cheats. Copied as a code, it is one line
            of text for another server, another PC or a friend, who pastes it
            into the field for the name of a preset.
Game rules  Weapon sets, the mystery box, the start round, chat commands and
            more. Everything here works without a mod for the players.
Mods        Script mods for the server, and one Workshop mod.
Mod menu    The menu in the game, and cheats that apply to every player.
Friends     The invite, a message for friends who have never joined, "Go
            public", "Check network" (which changes nothing), the addresses
            of this PC, and the way through a tunnel (4G/5G).
Automation  Opening hours, event hours (such as double points every weekend),
            daily restart, a preset for each day, stop when empty, messages
            in the game, Discord.
Scores      The best games and the best players, recorded when a game ends.
            Who gets further on a map than anybody before is told so in the
            game: "New record!" !round in the chat shows the record.
Setup       What to do next on a new PC, the checklist, Run setup, Repair
            files, getting the server files, and the folders.
Log         What the program did, and a line for commands to the server.
            "Copy problem report" puts what a helper needs to know on the
            clipboard, without passwords, account names, internet
            addresses and the names of players.

Keys: Ctrl+1 to Ctrl+9 open the pages, F5 looks for new maps and mods. The
Tab key reaches every button. Screen readers such as Narrator work too.
"Test the running server" on the Setup page asks the server that runs, in
ten seconds: do changes reach the game at once, do the scripts run, can
games be saved, are players known by their id? Best with you in the game.

A change made while the server runs: "Use now" puts the name, the password,
the start options and the game rules into the running game, and nobody is
dropped. For the rest, such as another map, there is "Restart now". The Setup
page lists the last changes with "Undo" next to each, which sets back only
that one.

A new PC, or Windows installed again? "Save a backup" on the Setup page puts
your settings, presets, scores, saved games, bans and script mods into one
file, and "Restore a backup" takes them back. The game and the server files
come from Steam. Your server's password is in the file: keep it to yourself.
With several servers, the backup of the first one has all of them in it.

Several servers on one PC, for example one with mods and one without: write a
name into "Several servers on this PC" on the Setup page and press "Add
server". It begins with your settings and has its own port, scores, saved
games and window; the list at the top left goes from one to the other. They
can run at the same time and share the files of the game.

If the window does not open or looks broken (very old graphics driver),
start BoiiiServerMakerClassic.exe in the program folder: the main functions
with plain Windows controls. Game rules and script mods you have chosen stay
on there; "bsm rules" and "bsm scripts" change them. "bsm automation" is the
Automation page.

Shortcut: "BoiiiServerMaker.exe --do start" opens the window and starts the
server straight away. "--do public" goes public.

Maps and mods
-------------
The gallery shows every Zombies map this PC can host: the official maps you
own and the Steam Workshop maps you are subscribed to (marked "Workshop").
To get more, subscribe in the Steam Workshop, let Steam finish downloading,
and press F5. Workshop content is linked into the server folder, never
copied.

When a map gets a new version, players who have it cannot join a server with
the old one. The window says so. Once Steam has updated the map on this PC,
the server restarts with it when nobody is playing, or press "Restart now".

There are two kinds of mods (Mods page):

Script mods   .gsc files that run on the server. Switch on as many as you
              like; they run together. They work for every player, and nobody
              has to download anything. Add them with "Add files", "Add
              folder", or drop files, folders or .zip archives on the window.
              If two of them change the same thing, the page says so: only
              one of the two then works. It also says when a script needs a
              file that is not there. If one has a mistake, the page shows
              the file and the line. A bad mistake ends the map, and nobody
              can join: the window then says "No map", names the mod, and
              offers "Switch it off and restart". A public server does not
              wait for you: it leaves out the broken part and starts again.
              "Use it again" brings the part back. A script can do everything
              the server can, so only add scripts from people you trust.
Workshop mod  One at a time; the game cannot load two, and they cannot be
              merged. Players need it too: BOIII offers them the download
              when they join and switches it on. The same goes for Workshop
              maps.

More than 4 players
-------------------
The game is made for four. Choose 5 to 8 under "Room for" (Host page), and a
script on the server makes room; players need no mod. Players 5 to 8 look
like one of the map's four characters, and see their points in a line of
their own. The original maps are adapted where they count on four players,
such as the teleporter of Kino der Toten and Pack-a-Punch on Shangri-La.
Workshop maps can have limits of their own.

Game rules
----------
Weapon set    What everybody starts with: two weapons of one kind, two by
              chance ("Lucky dip"), another one every round ("Roulette"), or
              the next one after every 15 kills ("Gun game"). The weapons
              are those of the map. New weapon models are files that every
              player needs, so they only come with a Workshop mod.
Mystery box   Every gun, only the weapon set, or only wonder weapons; for 10
              points; never moving; with Pack-a-Punched weapons.
Game          Start in a later round, a counter of the zombies left, no limit
              for perks, joining a running game at once, and points for
              players who come late. "Give back what they had": who drops out
              and joins again has their points, weapons and perks.
Players       A welcome text; chat commands (!help, !round, !stats, !players,
              !give NAME POINTS, !stuck); a new game when everybody has left;
              removing players who do nothing for some minutes; and a vote
              for the next map: !map shows the maps, !map 3 votes for one.
              Players can also vote a troublemaker out, if you allow it:
              !kick NAME. More than half of the others have to agree, and
              who has to go stays out for half an hour.
              When more than half agree, the game ends and that map comes
              next. The maps are those of your rotation, or without one all
              maps of the game on this PC. Whoever does not have a map's
              add-on (DLC) cannot stay when it comes.

Automation
----------
These work while the window is open, and in the background when you close it
and keep the server running.

Event hours         On the days you choose, everybody gets double points, a
                    mystery box for 10 points, or no perk limit. Nobody is
                    dropped when it begins and ends, and players are told.
Opening hours       The server opens by itself on the days you choose, for
                    example from 18:00 to 23:30, and public if it was
                    public the last time. At closing time a game can be
                    finished: the server stops once nobody is playing. You
                    can close the window: an icon near the clock waits for
                    the opening. A sleeping PC is woken up for it, if
                    Windows allows that (Power Options > "Allow wake
                    timers"). A PC that is switched off stays off. If you
                    start or stop the server yourself, that counts until
                    the next opening or closing time.
Restart every day   At the hour you choose, as soon as nobody is playing.
A preset for        The server turns to the preset of the day by itself: its
each day            map, mods, rules and cheats. That happens at the daily
                    restart or when it opens, so one of the two must be on.
Stop when empty     After the minutes you choose. Closes the router's port.
Tell me when        A notification from the icon near the clock, unless
somebody joins      you look at the window. Windows must have them on.
The server goes     When the game you play here keeps the PC busy, the server
first               still gets its turn at once, so your friends do not lag.
Messages            One per line; they take turns while somebody plays.
Your phone          A page for your phone, while the PC shows the game: who is
                    playing, why it lags, a message, remove a player, another
                    map, restart, stop and start. Scan the code with the
                    phone's camera. It works in your home network only and
                    opens nothing on the router; Windows asks once about its
                    firewall. Whoever has the link and is in your network can
                    do the same. "New link" makes the old one worthless. When
                    you close the window, an icon near the clock waits for
                    your phone.
Discord             One message in a channel that always shows whether the
                    server is online, the map, the players, the record on
                    the map and the last game. In Discord:
                    Edit Channel > Integrations > Webhooks > New Webhook >
                    Copy Webhook URL, and paste it on the page. How to join
                    is only shown if you switch it on: everybody in the
                    channel then sees the address and the password.
                    "Call the others" adds a short message when the first
                    player comes to an empty server.

Saving a game
-------------
In the game, open the mod menu > Save / Load and save to slot 1, 2 or 3.
Or switch on "Autosave every round" on the Host page. A new game does not
overwrite the autosave of the one before: those of the last three games stay
as "Earlier game", if they got beyond round 4.
A save keeps the round, the power, and each player's points, weapons
(with ammo, Pack-a-Punch and attachments) and perks. Doors, buildables,
gobblegums and easter-egg progress are not saved.

To continue later, even after closing the server: on the Host page, under
"Saved games", press Continue next to the save, then start the server.
It loads as soon as the first player is in. Players get their things back
by the id of their game, also with a new name. (Saves from an older version
go by the name.)
You can also load a slot at any time from the mod menu (same map only).

Map rotation
------------
On the Host page, add maps to the rotation to play them one after another.
When a game ends the next map loads; after the last it starts at the top.

Official maps only: the game changes the map itself.
With a workshop map in the rotation: this program changes the map, by
restarting the server on the next one a few seconds after the game ends
(the game itself crashes when it leaves a workshop map). Players are
dropped at the change and rejoin with the same invite.
From a terminal, "bsm next" does the same change by hand.
Every start and restart begins with the first map. You can change the
rotation while the server runs: it goes on behind the map being played.

Mod menu
--------
Switch on "Mod menu" on the Mod menu page and start (or restart) the
server.
In the game:

    open / close   hold AIM and press MELEE
    down           FIRE
    up             AIM
    select         USE
    back           MELEE

It also works with the D-pad of a controller, or keys 1 and 2 (up, down),
4 (select) and 3 (back). To use the arrow keys, press "Copy arrow-key
command" on that page and paste it once into the game console (~).
Every player who wants the arrow keys does this once; the game remembers.

The menu has:
  Player       god mode, infinite ammo, zombies ignore me, auto revive,
               invisible, run speed, unlimited sprint, no weapon spread, fly,
               third person, teleport, save and return to a position, revive
  Points       add, take, set to 0, double points for all
  Weapons      any weapon of the map, max ammo, Pack-a-Punch one or all,
               camos, drop, reset to the starting weapon
  Weapon sets  two weapons of one kind, for you or for everybody
  Perks        all, none, one, keep perks when down
  GobbleGums   any gum of the map
  Power-ups    drop any power-up of the map
  Zombies      kill all, insta-kill, freeze, speed, bring to crosshair,
               stop spawning, only headshots count
  Round        go to any round, next, skip
  Map          power, doors, mystery box, no perk limit, game speed, low
               gravity, end game, restart
  Places       go to a perk machine, the box, the power and others
  Everyone     god mode, ammo, points, perks, Pack-a-Punch, revive, teleport,
               freeze the other players
  Players      for one player: points, perks, ammo, revive, god mode, freeze,
               Pack-a-Punch, bring, go to, let into the menu, kick
  Save / Load  save to slot 1-3, load a slot or the autosave, autosave on/off
  Again        does once more what you did last
Fly: switch it on, then hold SPRINT to move where you look. Fly and
"Teleport to crosshair" can take you outside the map; the game normally
kills players there, so both switch that off for you until you respawn.

Who can open it: everybody, or only people you choose. Press the key next to a
player in the Players list (Host page), or pick them on the Mod menu page from
those who have played here. They are known by the id of their game, so nobody
gets in with a copied name. It counts at once, also while the server runs. A
name that you type goes by the name only, and anybody can take that.
Also: bsm trust NAME, bsm distrust NAME, bsm trust everybody

The switches under "For every player, from the start" work without the
menu: god mode, infinite ammo, all perks, insta-kill, double points, keep
perks, and starting points.

With everything switched off the server runs a normal game and no extra script
is placed in the server folder.

If it says "No map" or "Crashed", or stays at "loading the map"
---------------------------------------------------------------
Nobody can join then. The notice in the window says why, as far as BOIII says
it: a mistake in a script, a crash, too much for the game (a big map with many
mods), or a damaged file. Its buttons are the way out.

If the server stays at "Starting", or closed by itself, the notice shows what
BOIII warns about, for example a map or a file that is missing. A large
Workshop map can take some minutes on a slow PC.

A power cut or a full disk during setup can leave game files in the server
folder with the right size but damaged content. Stop the server and press
"Repair files" (command line: bsm setup --repair). It compares every game
file with the Steam install and the game and replaces the damaged ones.
Your own settings, logs and player data are left alone.

If the server folder is on the same drive as the game, nothing is copied: the
server uses the files that Steam has, and they take no extra room. Removing
the server folder leaves the game alone. But do not write over a game file in
the server folder by hand, because that changes it for the game, too. If the
server still has copies from an earlier version, the Setup page ("Folders")
shows how much room you can free, with a button. "Share the game's files"
there switches the sharing off; "Repair files" then makes copies again.

New versions of this program
----------------------------
Once a day the window asks GitHub for the number of the newest version. If
yours is older, a button below the menu says so. Press it to install the new
version (also: bsm update install); nothing is installed without you. The app
closes for a moment and opens again. Your settings stay, and a server that is
running goes on. The file comes from the release page of this project and is
run only if its checksum is the one that GitHub names.
For the portable version the button opens the page: stop the server, close the
window and unpack the new zip over the old files.
Setup > New versions of this app has the switch, and "Look now".

New versions of BOIII
---------------------
BOIII updates itself, but only when it starts. A server that runs for weeks
would keep its old version, and after some updates friends with the new one
cannot join ("Invalid protocol"). While a server runs, this program looks at
BOIII's list of files every six hours. When there is a new version it says
so, and starts the server again as soon as nobody is playing.

If your antivirus program blocks boiii.exe
------------------------------------------
BOIII changes the game while it runs, and some scanners take that for
something bad. They block boiii.exe or remove it, and the server cannot start.
Whether you trust it is your decision. This program downloads it only from
BOIII's own page: https://github.com/Ezz-lol/boiii-free/releases/latest
If you do: Windows Security > Virus & threat protection > Protection history,
choose the entry, then Actions > Allow or Restore. Start the server again
afterwards. The antivirus program can stay on.

The icon near the clock
-----------------------
While the server runs, with or without a window, the program's icon is near the
clock, perhaps behind the small arrow there. It names the map and the number of
players. A click opens the window; a right-click offers "Copy invite" and "Stop
server".

Who was here
------------
Scores page, "Who was here" (or: bsm visitors): who played on your server in
the last 30 days, when and for how long. Only this PC keeps the list.

If a friend is suddenly gone
----------------------------
The Host page says under the players who left in the last hour, and whether
the connection was lost or they left by themselves.

If a friend cannot get in
-------------------------
Ask what BOIII says to them, and look for it on the Friends page under "A
friend cannot get in?" (or: bsm join). The usual reasons:
- "No response": the server is not running, or not open to the internet.
- "No response" to somebody who could join before: your internet address has
  changed. Many providers give out a new one every day. The window says so;
  send the new invite ("Copy new invite").
- "Missing DLC map": every map except Shadows of Evil needs an add-on (DLC)
  of the game or a Workshop download. "Copy a message for friends" lists
  what your map needs.
- "Invalid sub-protocol": BOIII is older on one side. It updates itself when
  it starts, so both of you start again.

Playing on the same PC: the server uses UDP port 27017 by default and the
game uses another one, so both can run together. If the game was open first
and has that port, the server takes the next free one. The invite shows it.

Command line
------------
bsm.exe does the same from a terminal:

    bsm status
    bsm maps
    bsm mods
    bsm setup --map zm_zod --port 27017
    bsm setup --map zm_town --mod none --menu on --start-points 5000
    bsm start --wait 180
    bsm public
    bsm watch
    bsm autostart on
    bsm log --follow
    bsm update
    bsm test        (is everything well in the running server?)
    bsm lag         (why does it lag? run it while it does)
    bsm report
    bsm players
    bsm kick 2
    bsm say Restart in five minutes
    bsm rules weapon_set=gungame counter=on
    bsm scripts add mymod.zip
    bsm automation restart=5 stop_when_empty=60
    bsm automation open=18:00-23:30 open_days=mon-fri
    bsm automation event=18:00-24:00 event_days=fri-sun event_gives=points,box
    bsm changes undo 1
    bsm backup D:\
    bsm servers add Modded       (another server on this PC)
    bsm start --server Modded    (any command can be for that one)
    bsm play
    bsm restart     (a public server stays public)
    bsm stop
    bsm join
    bsm help

After "bsm public" the server is looked after in the background until "bsm
stop". After "bsm start" that takes one more command: bsm watch --background
"bsm status" names the last things that happened there, such as a crash and
the start after it; "bsm log --background" shows all of it.

Where things are kept
---------------------
Settings, logs and the server folder:  %LOCALAPPDATA%\BoiiiServerMaker
Script mods you added:                 script-mods in that folder
Errors of this program, if any:        crash.log in that folder
What the server itself says:           logs\server-*.log in that folder
  (written by server-output.exe, which starts the server; the Log page
  shows it under "Server")
Your own extra server settings:        <server folder>\zone\servermaker_custom.cfg
  (for your own admin tool, put  set rcon_password "..."  in there;
  otherwise the server gets a new random one at every start)
Links for BOIII, only if it cannot read
the name of your Windows account:       C:\ProgramData\BoiiiServerMaker

Portable use: create an empty file named portable.txt next to
BoiiiServerMaker.exe. Everything is then kept in a "data" folder beside the
program and the whole folder can be moved to another drive or PC.

The program folder itself can be moved or copied anywhere at any time.
Nothing in it depends on where it is.

Updating
--------
Press the button that says a newer version is out: see "New versions of this
program" above. Or run the new BoiiiServerMakerSetup.exe yourself; there you
can also choose another folder, to move the program. The program may stay
open: setup closes it and opens the new version. A server that is running
keeps running, and your settings, server folder and scores are kept. If a file
cannot be replaced, the old version stays complete.

Removing it
-----------
Windows Settings > Apps > Boiii Server Maker, or run uninstall.exe. A server
that is running is stopped, and its port on the router is closed.
The server folder and settings are kept; delete
%LOCALAPPDATA%\BoiiiServerMaker yourself if you do not want them.

LICENSES.txt has the license of this program, and those of the icons (Google's
Material Icons) and the libraries in it.

Not affiliated with Activision, Treyarch, Valve or the BOIII project.
