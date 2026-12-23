// Boiii Server Maker - in-game mod menu and start options for BOIII Zombies servers.
//
// Switched on by dvars that Boiii Server Maker writes into the server config:
//   bsm_menu          1 = players can open the mod menu
//   bsm_menu_only     1 = only for the people in the next two; 0 = for everyone
//   bsm_menu_players  lower-case player names separated by commas; ~ = a space
//   bsm_trusted       how many people are let in by their id, whatever they call
//                     themselves: bsm_trusted_1, _2 ... Each holds one id in all the
//                     ways the game may write it, with | between them
//   bsm_menu_change   anything new here: look again who may open the menu
//   bsm_god           1 = every player is invulnerable
//   bsm_ammo          1 = every player has infinite ammo
//   bsm_start_points  points every player has at least when they first spawn
//   bsm_start_perks   1 = every player starts with all perks of the map
//   bsm_instakill     1 = zombies die in one hit, all game
//   bsm_double_points 1 = double points, all game
//   bsm_keep_perks    1 = players keep their perks when they go down
//   bsm_scoreboard    1 = write each finished game to the game log for the scoreboard
//   bsm_record        the best game on a map so far: map|round|players, with ~ for
//                     a space. Told by Boiii Server Maker from its scoreboard
//                     while the server runs
//   bsm_autosave      1 = save the game at the start of every round (slot "auto")
//   bsm_autoload      slot to continue from when the game starts; empty = none
//   bsm_give_back     1 = who drops out and joins again gets back what they had
//   bsm_ask           anything new here: this script repeats it, for a test
//   bsm_change        anything new here: the host has changed some of the others
//                     while the game runs
//
// The menu gives, for one player or for all: weapons, weapon sets, camos,
// points, perks, GobbleGums and power-ups. It changes rounds, zombies, the
// mystery box and the speed of the game, brings players to places, and lets
// single players in or out of the menu.
//
// Menu controls:
//   open / close   hold AIM and press MELEE
//   down           FIRE
//   up             AIM
//   select         USE
//   back           MELEE
// The four action-slot buttons work as well: D-pad on a controller, keys
// 1 2 3 4 on a keyboard (or the arrow keys once bound to +actionslot):
//   up / down      action slot 1 / 2
//   select / back  action slot 4 / 3
#using scripts\shared\flag_shared;
#using scripts\zm\_zm;
#using scripts\zm\_zm_score;
#using scripts\zm\_zm_perks;
#using scripts\zm\_zm_weapons;
#using scripts\zm\_zm_utility;
#using scripts\zm\_zm_bgb;
#using scripts\zm\_zm_powerups;
#using scripts\zm\_zm_laststand;
#using scripts\zm\_zm_power;
#using scripts\shared\ai\zombie_utility;

autoexec function main()
{
    if (isdefined(level.bsm_running))
    {
        return;
    }
    level.bsm_running = true;

    // Lets the host tool confirm that this script was compiled and started.
    SetDvar("bsm_loaded", "1");

    level.bsm_menu = GetDvarInt("bsm_menu") != 0;
    level.bsm_god_all = GetDvarInt("bsm_god") != 0;
    level.bsm_ammo_all = GetDvarInt("bsm_ammo") != 0;
    level.bsm_instakill = GetDvarInt("bsm_instakill") != 0;
    level.bsm_double = GetDvarInt("bsm_double_points") != 0;
    level.bsm_keep_perks = GetDvarInt("bsm_keep_perks") != 0;
    level.bsm_freeze = false;
    level.bsm_zspeed = 0;
    level.bsm_gravity = false;
    level.bsm_freeze_players = false;
    level.bsm_lines = 10;
    level.bsm_time = 0;

    level.bsm_game_id = RandomInt(2000000000);
    level.bsm_give_back = GetDvarInt("bsm_give_back") != 0;
    level.bsm_remembered = [];

    level thread bsm_on_connect();
    level thread bsm_level_keep();
    level thread bsm_follow();
    level thread bsm_answer();
    level thread bsm_scoreboard();
    level thread bsm_record_watch();
    level.bsm_autosave = GetDvarInt("bsm_autosave") != 0;
    level thread bsm_autosave_watch();
    if (GetDvarString("bsm_autoload") != "")
    {
        level thread bsm_autoload(GetDvarString("bsm_autoload"));
    }
}

// When the game ends, writes one line for the game and one per player into
// the game log. Boiii Server Maker reads them for its scoreboard.
bsm_scoreboard()
{
    level waittill("end_game");
    if (GetDvarInt("bsm_scoreboard") == 0)
    {
        return;
    }
    players = GetPlayers();
    LogPrint("BSM_GAME;" + level.bsm_game_id + ";" + level.script + ";" + level.round_number + ";" + players.size + "\n");
    foreach (player in players)
    {
        LogPrint("BSM_PLAYER;" + level.bsm_game_id + ";" + player.name + ";" + bsm_number(player.kills) + ";" + bsm_number(player.score) + ";" + bsm_number(player.downs) + ";" + bsm_number(player.headshots) + "\n");
    }
}

// Says so when this game gets as far as the best one on this map, and further.
bsm_record_watch()
{
    level endon("end_game");
    below = false;
    near = false;
    for (;;)
    {
        wait 1;
        record = StrTok(GetDvarString("bsm_record"), "|");
        if (!isdefined(level.round_number) || GetDvarInt("bsm_scoreboard") == 0 || record.size < 2 || record[0] != level.script)
        {
            continue;
        }
        best = Int(record[1]);
        if (level.round_number < best)
        {
            // A game that starts at a high round has not come there by itself.
            below = true;
        }
        else if (below && level.round_number > best)
        {
            bsm_tell_all("^3New record!^7 Nobody has reached round " + level.round_number + " on this map before");
            return;
        }
        else if (below && !near)
        {
            near = true;
            bsm_tell_all("^3Round " + best + "^7 is the record on this map: one more round to beat it");
        }
    }
}

bsm_number(value)
{
    if (!isdefined(value))
    {
        return 0;
    }
    return value;
}

// Re-applies the game-wide switches once a second, so they also cover
// zombies that spawn later and survive the game's own power-up timers.
bsm_level_keep()
{
    level endon("end_game");
    insta_was = false;
    double_was = false;
    for (;;)
    {
        wait 1;
        players = GetPlayers();
        foreach (player in players)
        {
            if (isdefined(level.zombie_vars) && isdefined(level.zombie_vars[player.team]))
            {
                if (level.bsm_instakill)
                {
                    level.zombie_vars[player.team]["zombie_insta_kill"] = 1;
                }
                else if (insta_was)
                {
                    level.zombie_vars[player.team]["zombie_insta_kill"] = 0;
                }
                if (level.bsm_double)
                {
                    level.zombie_vars[player.team]["zombie_point_scalar"] = 2;
                }
                else if (double_was)
                {
                    level.zombie_vars[player.team]["zombie_point_scalar"] = 1;
                }
            }
            if (level.bsm_keep_perks)
            {
                player._retain_perks = true;
            }
        }
        insta_was = level.bsm_instakill;
        double_was = level.bsm_double;

        if (level.bsm_freeze || level.bsm_zspeed != 0)
        {
            zombies = GetAITeamArray(level.zombie_team);
            foreach (zombie in zombies)
            {
                if (!isdefined(zombie) || !IsAlive(zombie))
                {
                    continue;
                }
                if (level.bsm_freeze && !isdefined(zombie.bsm_frozen))
                {
                    zombie.bsm_frozen = true;
                    zombie PathMode("dont move");
                    zombie.ignoreall = true;
                }
                if (level.bsm_zspeed != 0 && (!isdefined(zombie.bsm_speed) || zombie.bsm_speed != level.bsm_zspeed))
                {
                    zombie.bsm_speed = level.bsm_zspeed;
                    zombie zombie_utility::set_zombie_run_cycle(bsm_zspeed_name(level.bsm_zspeed));
                }
            }
        }
    }
}

bsm_zspeed_name(index)
{
    switch (index)
    {
        case 1: return "walk";
        case 2: return "run";
        case 3: return "sprint";
    }
    return "normal";
}

bsm_on_connect()
{
    level endon("end_game");
    for (;;)
    {
        level waittill("connected", player);
        player thread bsm_player();
    }
}

bsm_player()
{
    self endon("disconnect");
    self waittill("spawned_player");
    wait 0.5;

    if (isdefined(self.bsm_started))
    {
        return;
    }
    self.bsm_started = true;
    self.bsm_god = false;
    self.bsm_god_applied = false;
    self.bsm_ammo = false;
    self.bsm_ignore = false;
    self.bsm_speed = 0;
    self.bsm_third = false;
    self.bsm_noclip = false;
    self.bsm_sprint = false;
    self.bsm_invisible = false;
    self.bsm_nospread = false;
    self.bsm_autorevive = false;
    self.bsm_frozen = false;
    self.bsm_open = false;
    self.bsm_set_for_all = false;
    self.bsm_set_upgraded = false;
    self.bsm_camo = 0;
    self.bsm_round = level.round_number;

    self thread bsm_keep_applied();
    self bsm_start_options();
    before = undefined;
    if (level.bsm_give_back)
    {
        before = self bsm_remembered();
    }
    if (isdefined(before))
    {
        self thread bsm_come_back(before);
    }
    else
    {
        // A loaded save may hold this player's points, weapons and perks.
        self thread bsm_apply_pending();
        if (level.bsm_give_back)
        {
            self thread bsm_remember();
        }
    }

    self.bsm_on_list = level.bsm_menu && self bsm_allowed();
    if (self.bsm_on_list)
    {
        self bsm_let_in();
    }
}

// The host has changed something while the game runs. Only what is different
// now counts: the rest may have been switched in the menu since.
bsm_follow()
{
    level endon("end_game");
    names = StrTok("bsm_menu,bsm_god,bsm_ammo,bsm_instakill,bsm_double_points,bsm_keep_perks,bsm_autosave,bsm_give_back", ",");
    known = [];
    foreach (name in names)
    {
        known[name] = GetDvarInt(name);
    }
    last = GetDvarString("bsm_change");
    last_list = GetDvarString("bsm_menu_change");
    for (;;)
    {
        wait 1;
        list = GetDvarString("bsm_menu_change");
        if (GetDvarString("bsm_change") != last)
        {
            last = GetDvarString("bsm_change");
            foreach (name in names)
            {
                value = GetDvarInt(name);
                if (value != known[name])
                {
                    known[name] = value;
                    bsm_switch(name, value != 0);
                }
            }
        }
        else if (list == last_list)
        {
            continue;
        }
        last_list = list;
        bsm_look_at_the_list();
    }
}

// "Test the running server" in the window has a new value in bsm_ask: this
// repeats it, with the ids of the players, and shows that files can be written.
bsm_answer()
{
    last = GetDvarString("bsm_ask");
    for (;;)
    {
        wait 0.5;
        ask = GetDvarString("bsm_ask");
        if (ask == last)
        {
            continue;
        }
        last = ask;
        answer = ask;
        foreach (player in GetPlayers())
        {
            id = player bsm_id();
            if (id == "")
            {
                id = "-";
            }
            answer += " " + id;
        }
        SetDvar("bsm_answer_menu", answer);
        writefile("servermaker/test.txt", answer);
    }
}

bsm_switch(name, on)
{
    switch (name)
    {
        case "bsm_menu":
            level.bsm_menu = on;
            break;
        case "bsm_god":
            level.bsm_god_all = on;
            break;
        case "bsm_ammo":
            level.bsm_ammo_all = on;
            break;
        case "bsm_instakill":
            level.bsm_instakill = on;
            break;
        case "bsm_double_points":
            level.bsm_double = on;
            break;
        case "bsm_keep_perks":
            level.bsm_keep_perks = on;
            if (!on)
            {
                bsm_stop_keeping_perks();
            }
            break;
        case "bsm_autosave":
            level.bsm_autosave = on;
            break;
        case "bsm_give_back":
            level.bsm_give_back = on;
            if (on)
            {
                foreach (player in GetPlayers())
                {
                    if (isdefined(player.bsm_started))
                    {
                        player thread bsm_remember();
                    }
                }
            }
            break;
    }
}

bsm_stop_keeping_perks()
{
    players = GetPlayers();
    foreach (player in players)
    {
        player._retain_perks = false;
    }
}

// Who may open the menu? Whoever a change does not concern stays as they are:
// they may have been let in, or out, in the game.
bsm_look_at_the_list()
{
    players = GetPlayers();
    foreach (player in players)
    {
        if (!isdefined(player.bsm_on_list))
        {
            continue;
        }
        on_list = level.bsm_menu && player bsm_allowed();
        if (on_list == player.bsm_on_list)
        {
            continue;
        }
        player.bsm_on_list = on_list;
        if (on_list)
        {
            player bsm_let_in();
        }
        else
        {
            player bsm_shut_out();
        }
    }
}

// Lets this player open the menu.
bsm_let_in()
{
    if (isdefined(self.bsm_may) && self.bsm_may)
    {
        return;
    }
    self.bsm_may = true;
    self thread bsm_menu_think();
    self iprintlnbold("Mod menu: hold AIM and press MELEE");
}

bsm_shut_out()
{
    self.bsm_may = false;
    if (self.bsm_open)
    {
        self bsm_menu_close();
    }
    self notify("bsm_shut_out");
}

// Tells a player from all others, whatever they call themselves: BOIII has
// checked the id when they joined. A name can be anybody's.
bsm_id()
{
    id = self GetXuid();
    if (!isdefined(id) || "" + id == "0")
    {
        return "";
    }
    return ToLower("" + id);
}

bsm_allowed()
{
    if (GetDvarInt("bsm_menu_only") == 0)
    {
        return true;
    }
    id = self bsm_id();
    other = ToLower("" + self GetXuid(1));
    count = GetDvarInt("bsm_trusted");
    for (i = 1; i <= count; i++)
    {
        forms = StrTok(GetDvarString("bsm_trusted_" + i), "|");
        foreach (form in forms)
        {
            if (id != "" && (form == id || form == other))
            {
                return true;
            }
        }
    }
    me = "";
    words = StrTok(ToLower(self.name), " ");
    foreach (word in words)
    {
        if (me != "")
        {
            me = me + "~";
        }
        me = me + word;
    }
    names = StrTok(ToLower(GetDvarString("bsm_menu_players")), ",");
    foreach (name in names)
    {
        if (name != "" && name == me)
        {
            return true;
        }
    }
    return false;
}

bsm_start_options()
{
    points = GetDvarInt("bsm_start_points");
    if (points > 0 && self.score < points)
    {
        self zm_score::add_to_player_score(points - self.score);
    }
    if (GetDvarInt("bsm_start_perks") != 0)
    {
        self bsm_give_all_perks();
    }
}

// Re-applies switched-on options so they survive revives, respawns and weapon changes.
bsm_keep_applied()
{
    self endon("disconnect");
    ticks = 0;
    for (;;)
    {
        wait 0.2;
        ticks++;

        if (self.bsm_ammo || level.bsm_ammo_all)
        {
            weapon = self GetCurrentWeapon();
            if (isdefined(weapon) && weapon != level.weaponNone)
            {
                self SetWeaponAmmoClip(weapon, weapon.clipSize);
                self GiveMaxAmmo(weapon);
            }
            // Grenades and the other carried weapons once a second.
            if (ticks % 5 == 0)
            {
                self bsm_max_ammo();
            }
        }

        if (ticks % 5 == 0)
        {
            if (self.bsm_god || level.bsm_god_all)
            {
                self EnableInvulnerability();
                self.bsm_god_applied = true;
            }
            else if (self.bsm_god_applied)
            {
                self DisableInvulnerability();
                self.bsm_god_applied = false;
            }
            if (self.bsm_ignore)
            {
                self.ignoreme = true;
            }
            if (self.bsm_speed > 0)
            {
                self SetMoveSpeedScale(bsm_speed_scale(self.bsm_speed));
            }
            if (self.bsm_autorevive && isdefined(self.laststand) && self.laststand)
            {
                self zm_laststand::auto_revive(self);
            }
        }
    }
}

bsm_speed_scale(index)
{
    switch (index)
    {
        case 1: return 1.5;
        case 2: return 2;
        case 3: return 3;
    }
    return 1;
}

bsm_speed_label(index)
{
    switch (index)
    {
        case 1: return "x1.5";
        case 2: return "x2";
        case 3: return "x3";
    }
    return "normal";
}

// ---------------------------------------------------------------- menu input

bsm_menu_think()
{
    self endon("disconnect");
    self endon("bsm_shut_out");
    for (;;)
    {
        wait 0.05;

        if (!self.bsm_open)
        {
            if (self AdsButtonPressed() && self MeleeButtonPressed())
            {
                self bsm_menu_open();
                self bsm_wait_release();
            }
            continue;
        }

        // Action slots: D-pad, keys 1-4, or arrow keys bound to them.
        if (self ActionSlotOneButtonPressed())
        {
            self bsm_menu_move(-1);
            wait 0.15;
            continue;
        }
        if (self ActionSlotTwoButtonPressed())
        {
            self bsm_menu_move(1);
            wait 0.15;
            continue;
        }
        if (self ActionSlotFourButtonPressed())
        {
            self bsm_menu_select();
            while (self ActionSlotFourButtonPressed())
            {
                wait 0.05;
            }
            continue;
        }
        if (self ActionSlotThreeButtonPressed())
        {
            self bsm_menu_back();
            while (self ActionSlotThreeButtonPressed())
            {
                wait 0.05;
            }
            continue;
        }

        if (self MeleeButtonPressed())
        {
            if (self AdsButtonPressed())
            {
                self bsm_menu_close();
            }
            else
            {
                self bsm_menu_back();
            }
            self bsm_wait_release();
        }
        else if (self UseButtonPressed())
        {
            self bsm_menu_select();
            while (self UseButtonPressed())
            {
                wait 0.05;
            }
        }
        else if (self AttackButtonPressed())
        {
            self bsm_menu_move(1);
            wait 0.13;
        }
        else if (self AdsButtonPressed())
        {
            self bsm_menu_move(-1);
            wait 0.13;
        }
    }
}

bsm_wait_release()
{
    while (self MeleeButtonPressed() || self AdsButtonPressed())
    {
        wait 0.05;
    }
}

// Opens at the place where it was closed, for whoever does one thing often.
bsm_menu_open()
{
    self.bsm_open = true;
    if (!isdefined(self.bsm_menu_id))
    {
        self.bsm_stack_menu = [];
        self.bsm_stack_cursor = [];
        self.bsm_menu_id = "main";
        self.bsm_cursor = 0;
        self.bsm_scroll = 0;
    }
    self bsm_hud_create();
    self bsm_build(self.bsm_menu_id);
    self bsm_clamp_cursor();
    self bsm_draw();
}

bsm_menu_close()
{
    self.bsm_open = false;
    self bsm_hud_destroy();
}

bsm_menu_back()
{
    depth = self.bsm_stack_menu.size;
    if (depth == 0)
    {
        self bsm_menu_close();
        return;
    }
    self.bsm_menu_id = self.bsm_stack_menu[depth - 1];
    self.bsm_cursor = self.bsm_stack_cursor[depth - 1];
    self.bsm_stack_menu[depth - 1] = undefined;
    self.bsm_stack_cursor[depth - 1] = undefined;
    self bsm_build(self.bsm_menu_id);
    self bsm_clamp_cursor();
    self bsm_draw();
}

bsm_menu_enter(menu_id)
{
    depth = self.bsm_stack_menu.size;
    self.bsm_stack_menu[depth] = self.bsm_menu_id;
    self.bsm_stack_cursor[depth] = self.bsm_cursor;
    self.bsm_menu_id = menu_id;
    self.bsm_cursor = 0;
    self.bsm_scroll = 0;
    self bsm_build(menu_id);
    self bsm_draw();
}

bsm_menu_move(step)
{
    count = self.bsm_items.size;
    if (count == 0)
    {
        return;
    }
    self.bsm_cursor = self.bsm_cursor + step;
    if (self.bsm_cursor >= count)
    {
        self.bsm_cursor = 0;
    }
    if (self.bsm_cursor < 0)
    {
        self.bsm_cursor = count - 1;
    }
    self bsm_clamp_cursor();
    self bsm_draw();
}

bsm_clamp_cursor()
{
    count = self.bsm_items.size;
    if (self.bsm_cursor >= count)
    {
        self.bsm_cursor = count - 1;
    }
    if (self.bsm_cursor < 0)
    {
        self.bsm_cursor = 0;
    }
    if (self.bsm_cursor < self.bsm_scroll)
    {
        self.bsm_scroll = self.bsm_cursor;
    }
    if (self.bsm_cursor >= self.bsm_scroll + level.bsm_lines)
    {
        self.bsm_scroll = self.bsm_cursor - level.bsm_lines + 1;
    }
    if (self.bsm_scroll < 0)
    {
        self.bsm_scroll = 0;
    }
}

bsm_menu_select()
{
    if (self.bsm_items.size == 0)
    {
        return;
    }
    item = self.bsm_items[self.bsm_cursor];
    if (item.action == "none")
    {
        return;
    }
    if (item.action == "menu")
    {
        self bsm_menu_enter(item.arg);
        return;
    }
    if (item.action == "target")
    {
        self.bsm_target = item.arg;
        self bsm_menu_enter("target");
        return;
    }
    if (item.action == "class")
    {
        self.bsm_class_shown = item.arg;
        self bsm_menu_enter("give");
        return;
    }
    if (item.action == "again")
    {
        item = item.arg;
    }
    else
    {
        self.bsm_last = item;
    }

    self bsm_run(item.action, item.arg);

    // Labels of switches change, and lists (players, weapons) may have changed.
    if (self.bsm_open)
    {
        self bsm_build(self.bsm_menu_id);
        self bsm_clamp_cursor();
        self bsm_draw();
    }
}

// ----------------------------------------------------------------------- hud

bsm_hud_text(x, y, scale)
{
    elem = NewClientHudElem(self);
    elem.horzAlign = "left";
    elem.vertAlign = "top";
    elem.alignX = "left";
    elem.alignY = "top";
    elem.x = x;
    elem.y = y;
    elem.fontScale = scale;
    elem.alpha = 1;
    elem.sort = 20;
    elem.foreground = true;
    elem.hidewheninmenu = true;
    elem.color = (1, 1, 1);
    return elem;
}

bsm_hud_box(x, y, width, height, color, alpha, sort)
{
    box = NewClientHudElem(self);
    box.horzAlign = "left";
    box.vertAlign = "top";
    box.alignX = "left";
    box.alignY = "top";
    box.x = x;
    box.y = y;
    box.sort = sort;
    box.foreground = false;
    box.hidewheninmenu = true;
    box.color = color;
    box.alpha = alpha;
    box SetShader("white", width, height);
    return box;
}

bsm_hud_create()
{
    self.bsm_hud_boxes = [];
    // Background, title bar with a line below it, and the bar behind the
    // selected entry.
    self.bsm_hud_boxes[0] = self bsm_hud_box(20, 90, 280, 78 + level.bsm_lines * 16, (0.03, 0.03, 0.05), 0.75, 10);
    self.bsm_hud_boxes[1] = self bsm_hud_box(20, 90, 280, 24, (0.35, 0.08, 0.05), 0.9, 11);
    self.bsm_hud_boxes[2] = self bsm_hud_box(20, 114, 280, 2, (1, 0.6, 0.15), 1, 12);
    self.bsm_hud_bar = self bsm_hud_box(20, 119, 280, 16, (1, 0.6, 0.15), 0.28, 13);

    self.bsm_hud_title = self bsm_hud_text(30, 94, 1.5);
    self.bsm_hud_title.color = (1, 0.85, 0.5);

    self.bsm_hud_count = self bsm_hud_text(290, 96, 1.1);
    self.bsm_hud_count.alignX = "right";
    self.bsm_hud_count.color = (0.8, 0.8, 0.8);

    self.bsm_hud_hint = self bsm_hud_text(30, 124 + level.bsm_lines * 16, 1.1);
    self.bsm_hud_hint.color = (0.75, 0.85, 1);

    self.bsm_hud_lines = [];
    for (i = 0; i < level.bsm_lines; i++)
    {
        self.bsm_hud_lines[i] = self bsm_hud_text(30, 120 + i * 16, 1.3);
    }

    self.bsm_hud_help = self bsm_hud_text(30, 148 + level.bsm_lines * 16, 1);
    self.bsm_hud_help.color = (0.6, 0.6, 0.6);
    self.bsm_hud_help SetText("^3FIRE^7 down  ^3AIM^7 up  ^3USE^7 choose  ^3MELEE^7 back");
}

bsm_hud_destroy()
{
    if (isdefined(self.bsm_hud_boxes))
    {
        foreach (box in self.bsm_hud_boxes)
        {
            if (isdefined(box))
            {
                box Destroy();
            }
        }
    }
    if (isdefined(self.bsm_hud_bar))
    {
        self.bsm_hud_bar Destroy();
    }
    if (isdefined(self.bsm_hud_count))
    {
        self.bsm_hud_count Destroy();
    }
    if (isdefined(self.bsm_hud_hint))
    {
        self.bsm_hud_hint Destroy();
    }
    if (isdefined(self.bsm_hud_title))
    {
        self.bsm_hud_title Destroy();
    }
    if (isdefined(self.bsm_hud_help))
    {
        self.bsm_hud_help Destroy();
    }
    if (isdefined(self.bsm_hud_lines))
    {
        foreach (line in self.bsm_hud_lines)
        {
            if (isdefined(line))
            {
                line Destroy();
            }
        }
    }
    self.bsm_hud_lines = undefined;
}

bsm_draw()
{
    count = self.bsm_items.size;
    self.bsm_hud_title SetText(self.bsm_title);
    self.bsm_hud_count SetText((self.bsm_cursor + 1) + " / " + count);
    self.bsm_hud_count.alpha = 0;
    if (count > level.bsm_lines)
    {
        self.bsm_hud_count.alpha = 1;
    }
    hint = " ";
    if (self.bsm_cursor < count && isdefined(self.bsm_items[self.bsm_cursor].hint))
    {
        hint = self.bsm_items[self.bsm_cursor].hint;
    }
    self.bsm_hud_hint SetText(hint);
    self.bsm_hud_bar.y = 119 + (self.bsm_cursor - self.bsm_scroll) * 16;
    for (i = 0; i < level.bsm_lines; i++)
    {
        line = self.bsm_hud_lines[i];
        index = self.bsm_scroll + i;
        if (index < self.bsm_items.size)
        {
            line SetText(self.bsm_items[index].label);
            line.alpha = 1;
            if (index == self.bsm_cursor)
            {
                line.color = (1, 0.85, 0.4);
            }
            else
            {
                line.color = (1, 1, 1);
            }
        }
        else
        {
            line.alpha = 0;
        }
    }
}

// --------------------------------------------------------------------- menus

// `hint` is shown below the list while the entry is selected; it may be left out.
bsm_add(label, action, arg, hint)
{
    item = SpawnStruct();
    item.label = label;
    item.action = action;
    item.arg = arg;
    item.hint = hint;
    self.bsm_items[self.bsm_items.size] = item;
}

bsm_on_off(value)
{
    if (isdefined(value) && value)
    {
        return "^2ON";
    }
    return "^1OFF";
}

bsm_build(menu_id)
{
    self.bsm_items = [];
    switch (menu_id)
    {
        case "main":
            self.bsm_title = "MOD MENU";
            self bsm_add("Player >", "menu", "player", "God mode, ammo, speed, flying");
            self bsm_add("Points >", "menu", "points", "Give or take points");
            self bsm_add("Weapons >", "menu", "weapons", "Every weapon of this map, camos");
            self bsm_add("Weapon sets >", "menu", "sets", "Two weapons of one kind, for you or all");
            self bsm_add("Perks >", "menu", "perks", "One perk, or all of them");
            self bsm_add("GobbleGums >", "menu", "gums", "Any gum, without a machine");
            self bsm_add("Power-ups >", "menu", "powerups", "Drops one in front of you");
            self bsm_add("Zombies >", "menu", "zombies", "Kill, freeze, slow down, collect");
            self bsm_add("Round >", "menu", "round", "Go to any round");
            self bsm_add("Map >", "menu", "map", "Power, doors, mystery box, speed");
            self bsm_add("Places >", "menu", "places", "Go to a perk, the box or the power");
            self bsm_add("Everyone >", "menu", "everyone", "For all players at once");
            self bsm_add("Players >", "menu", "players", "One player: help, bring, kick");
            self bsm_add("Save / Load >", "menu", "saves", "Round, points, weapons and perks");
            if (isdefined(self.bsm_last))
            {
                self bsm_add("Again: " + self.bsm_last.label, "again", self.bsm_last, "What you did last");
            }
            break;

        case "player":
            self.bsm_title = "PLAYER";
            self bsm_add("God mode: " + bsm_on_off(self.bsm_god), "god", 0);
            self bsm_add("Infinite ammo: " + bsm_on_off(self.bsm_ammo), "ammo", 0);
            self bsm_add("Zombies ignore me: " + bsm_on_off(self.bsm_ignore), "ignore", 0);
            self bsm_add("Auto revive: " + bsm_on_off(self.bsm_autorevive), "autorevive", 0);
            self bsm_add("Invisible: " + bsm_on_off(self.bsm_invisible), "invisible", 0);
            self bsm_add("Run speed: " + bsm_speed_label(self.bsm_speed), "fast", 0);
            self bsm_add("Unlimited sprint: " + bsm_on_off(self.bsm_sprint), "sprint", 0);
            self bsm_add("No weapon spread: " + bsm_on_off(self.bsm_nospread), "nospread", 0);
            self bsm_add("Fly (hold SPRINT to move): " + bsm_on_off(self.bsm_noclip), "noclip", 0);
            self bsm_add("Third person: " + bsm_on_off(self.bsm_third), "third", 0);
            self bsm_add("Teleport to crosshair", "tp_cross", 0);
            self bsm_add("Save this position", "pos_save", 0);
            self bsm_add("Return to saved position", "pos_load", 0);
            self bsm_add("Revive me", "revive_me", 0);
            break;

        case "points":
            self.bsm_title = "POINTS";
            self bsm_add("+1,000", "points", 1000);
            self bsm_add("+10,000", "points", 10000);
            self bsm_add("+100,000", "points", 100000);
            self bsm_add("+1,000,000", "points", 1000000);
            self bsm_add("-10,000", "points", -10000);
            self bsm_add("Set to 0", "points_zero", 0);
            self bsm_add("Double points for all: " + bsm_on_off(level.bsm_double), "double", 0);
            break;

        case "weapons":
            self.bsm_title = "WEAPONS";
            self bsm_add("Max ammo (all my weapons)", "maxammo", 0);
            self bsm_add("Pack-a-Punch current weapon", "pap", 0);
            self bsm_add("Pack-a-Punch all my weapons", "pap_all", 0);
            self bsm_add("Camo >", "menu", "camo", "Paint the weapon in your hands");
            self bsm_add("Drop current weapon", "drop", 0);
            self bsm_add("Reset to starting weapon", "takeall", 0);
            // The weapons of this map by kind, so that no list gets too long.
            kinds = bsm_kinds();
            foreach (kind in kinds)
            {
                count = bsm_weapons_of(kind).size;
                if (count > 0)
                {
                    self bsm_add(bsm_kind_name(kind) + " (" + count + ") >", "class", kind);
                }
            }
            break;

        case "camo":
            self.bsm_title = "CAMO";
            self bsm_add("Next camo (now " + self.bsm_camo + ")", "camo", self.bsm_camo + 1, "Steps through all camos of the game");
            self bsm_add("Previous camo", "camo", self.bsm_camo - 1);
            self bsm_add("10 further", "camo", self.bsm_camo + 10);
            self bsm_add("Any camo", "camo_any", 0);
            self bsm_add("No camo", "camo", 0);
            if (isdefined(level.pack_a_punch_camo_index))
            {
                self bsm_add("Pack-a-Punch: this map", "camo", level.pack_a_punch_camo_index);
            }
            self bsm_add("Pack-a-Punch: Shadows of Evil", "camo", 26);
            self bsm_add("Pack-a-Punch: The Giant", "camo", 42);
            self bsm_add("Pack-a-Punch: Der Eisendrache", "camo", 75);
            self bsm_add("Pack-a-Punch: Zetsubou No Shima", "camo", 81);
            self bsm_add("Pack-a-Punch: Gorod Krovi", "camo", 84);
            self bsm_add("Pack-a-Punch: Revelations", "camo", 121);
            self bsm_add("Pack-a-Punch: Zombies Chronicles", "camo", 132);
            self bsm_add("Pack-a-Punch: Origins", "camo", 133);
            break;

        case "sets":
            self.bsm_title = "WEAPON SETS";
            who = "me";
            if (self.bsm_set_for_all)
            {
                who = "everyone";
            }
            self bsm_add("For: ^3" + who, "set_who", 0, "Who gets the weapons");
            self bsm_add("Pack-a-Punched: " + bsm_on_off(self.bsm_set_upgraded), "set_up", 0);
            kinds = bsm_kinds();
            foreach (kind in kinds)
            {
                if (kind != "wonder" && kind != "other" && bsm_weapons_of(kind).size > 0)
                {
                    self bsm_add("Two " + bsm_kind_name(kind), "set", kind, "Replaces the weapons held now");
                }
            }
            self bsm_add("Two weapons by chance", "set", "mixed", "Replaces the weapons held now");
            if (bsm_weapons_of("wonder").size > 0)
            {
                self bsm_add("One wonder weapon", "set", "wonder", "Replaces the weapons held now");
            }
            break;

        case "give":
            self.bsm_title = bsm_kind_name(self.bsm_class_shown);
            weapons = bsm_weapons_of(self.bsm_class_shown);
            foreach (weapon in weapons)
            {
                self bsm_add(bsm_weapon_name(weapon), "give", weapon, weapon.name);
            }
            break;

        case "gums":
            self.bsm_title = "GOBBLEGUMS";
            if (!isdefined(level.bgb) || level.bgb.size == 0)
            {
                self bsm_add("This map has none", "none", 0);
                break;
            }
            self bsm_add("Spit it out", "gum", "none", "Takes the gum you have now");
            names = GetArrayKeys(level.bgb);
            foreach (name in names)
            {
                self bsm_add(bsm_words(GetSubStr(name, 7)), "gum", name);
            }
            break;

        case "places":
            self.bsm_title = "PLACES";
            places = bsm_places();
            foreach (place in places)
            {
                self bsm_add(place.name, "place", place.origin);
            }
            if (places.size == 0)
            {
                self bsm_add("None found on this map", "none", 0);
            }
            break;

        case "perks":
            self.bsm_title = "PERKS";
            self bsm_add("Give all perks", "perks_all", 0);
            self bsm_add("Remove all perks", "perks_none", 0);
            self bsm_add("Keep perks when down: " + bsm_on_off(level.bsm_keep_perks), "keep_perks", 0);
            perks = bsm_map_perks();
            foreach (perk in perks)
            {
                self bsm_add(bsm_perk_name(perk), "perk", perk);
            }
            break;

        case "powerups":
            self.bsm_title = "DROP POWER-UP";
            if (isdefined(level.zombie_powerups))
            {
                names = GetArrayKeys(level.zombie_powerups);
                foreach (name in names)
                {
                    self bsm_add(bsm_words(name), "powerup", name);
                }
            }
            break;

        case "zombies":
            self.bsm_title = "ZOMBIES";
            self bsm_add("Kill all zombies", "killall", 0);
            self bsm_add("Insta-kill: " + bsm_on_off(level.bsm_instakill), "instakill", 0);
            self bsm_add("Freeze zombies: " + bsm_on_off(level.bsm_freeze), "freeze", 0);
            self bsm_add("Zombie speed: " + bsm_zspeed_name(level.bsm_zspeed), "zspeed", 0);
            self bsm_add("Bring zombies to crosshair", "ztele", 0);
            self bsm_add("Zombie spawning: " + bsm_on_off(level flag::get("spawn_zombies")), "spawns", 0);
            self bsm_add("Only headshots count: " + bsm_on_off(level.headshots_only), "headshots", 0, "Nothing else hurts a zombie");
            break;

        case "round":
            self.bsm_title = "ROUND " + level.round_number;
            self bsm_add("Go to round ^3" + self.bsm_round, "round_set", self.bsm_round, "Set the number with the entries below");
            self bsm_add("   +1", "round_pick", 1);
            self bsm_add("   +10", "round_pick", 10);
            self bsm_add("   -1", "round_pick", -1);
            self bsm_add("   -10", "round_pick", -10);
            self bsm_add("Next round", "round_add", 1);
            self bsm_add("Skip 5 rounds", "round_add", 5);
            self bsm_add("Skip 10 rounds", "round_add", 10);
            self bsm_add("Go to round 20", "round_set", 20);
            self bsm_add("Go to round 30", "round_set", 30);
            self bsm_add("Go to round 50", "round_set", 50);
            self bsm_add("Go to round 100", "round_set", 100);
            self bsm_add("Go to round 255", "round_set", 255);
            break;

        case "map":
            self.bsm_title = "MAP";
            self bsm_add("Turn power on", "power", 0);
            self bsm_add("Open all doors", "doors", 0);
            self bsm_add("Mystery box costs 10: " + bsm_on_off(level.bsm_cheap_box), "box_cheap", 0);
            self bsm_add("Mystery box stays: " + bsm_on_off(GetDvarString("magic_chest_movable") == "0"), "box_stays", 0, "It never moves to another place");
            self bsm_add("Every gun in the box", "box_all", 0, "Also those that are only on the walls");
            self bsm_add("No perk limit: " + bsm_on_off(isdefined(level.perk_purchase_limit) && level.perk_purchase_limit > 50), "perk_limit", 0);
            self bsm_add("Game speed: " + bsm_time_label(level.bsm_time), "time", 0, "Slow motion for everybody");
            self bsm_add("Low gravity: " + bsm_on_off(level.bsm_gravity), "gravity", 0);
            self bsm_add("End game", "endgame", 0);
            self bsm_add("Restart map", "restart", 0);
            break;

        case "everyone":
            self.bsm_title = "EVERYONE";
            self bsm_add("God mode for all: " + bsm_on_off(level.bsm_god_all), "all_god", 0);
            self bsm_add("Infinite ammo for all: " + bsm_on_off(level.bsm_ammo_all), "all_ammo", 0);
            self bsm_add("+10,000 points each", "all_points", 10000);
            self bsm_add("All perks for all", "all_perks", 0);
            self bsm_add("Max ammo for all", "all_maxammo", 0);
            self bsm_add("Pack-a-Punch everyone's weapons", "all_pap", 0);
            self bsm_add("Revive everyone", "all_revive", 0);
            self bsm_add("Teleport everyone to me", "all_tp", 0);
            self bsm_add("Freeze the other players: " + bsm_on_off(level.bsm_freeze_players), "all_freeze", 0);
            break;

        case "saves":
            self.bsm_title = "SAVE / LOAD";
            self bsm_add("Save to slot 1: " + bsm_slot_text("1"), "save", "1");
            self bsm_add("Save to slot 2: " + bsm_slot_text("2"), "save", "2");
            self bsm_add("Save to slot 3: " + bsm_slot_text("3"), "save", "3");
            self bsm_add("Load slot 1: " + bsm_slot_text("1"), "load", "1");
            self bsm_add("Load slot 2: " + bsm_slot_text("2"), "load", "2");
            self bsm_add("Load slot 3: " + bsm_slot_text("3"), "load", "3");
            self bsm_add("Load autosave: " + bsm_slot_text("auto"), "load", "auto");
            foreach (slot in array("old1", "old2", "old3"))
            {
                if (fileexists(bsm_save_path(slot)))
                {
                    self bsm_add("Load earlier game: " + bsm_slot_text(slot), "load", slot);
                }
            }
            self bsm_add("Autosave every round: " + bsm_on_off(level.bsm_autosave), "autosave", 0);
            break;

        case "players":
            self.bsm_title = "PLAYERS";
            players = GetPlayers();
            foreach (player in players)
            {
                self bsm_add(player.name + " >", "target", player);
            }
            break;

        case "target":
            if (!isdefined(self.bsm_target))
            {
                self.bsm_title = "PLAYER LEFT";
                break;
            }
            self.bsm_title = self.bsm_target.name;
            self bsm_add("+10,000 points", "t_points", 10000);
            self bsm_add("All perks", "t_perks", 0);
            self bsm_add("Max ammo", "t_maxammo", 0);
            self bsm_add("Revive", "t_revive", 0);
            self bsm_add("God mode: " + bsm_on_off(self.bsm_target.bsm_god), "t_god", 0);
            self bsm_add("Frozen: " + bsm_on_off(self.bsm_target.bsm_frozen), "t_freeze", 0);
            self bsm_add("Pack-a-Punch their weapons", "t_pap", 0);
            self bsm_add("Bring to me", "t_bring", 0);
            self bsm_add("Go to player", "t_goto", 0);
            self bsm_add("May use this menu: " + bsm_on_off(self.bsm_target.bsm_may), "t_menu", 0, "Until the server starts again");
            self bsm_add("Kick from server", "t_kick", 0);
            break;

        default:
            self.bsm_title = "MOD MENU";
            break;
    }
}

// ------------------------------------------------------------------- actions

bsm_run(action, arg)
{
    switch (action)
    {
        case "god":
            self.bsm_god = !self.bsm_god;
            if (self.bsm_god)
            {
                self EnableInvulnerability();
                self.bsm_god_applied = true;
            }
            break;
        case "ammo":
            self.bsm_ammo = !self.bsm_ammo;
            break;
        case "ignore":
            self.bsm_ignore = !self.bsm_ignore;
            self.ignoreme = self.bsm_ignore;
            break;
        case "fast":
            self.bsm_speed = self.bsm_speed + 1;
            if (self.bsm_speed > 3)
            {
                self.bsm_speed = 0;
            }
            self SetMoveSpeedScale(bsm_speed_scale(self.bsm_speed));
            break;
        case "autorevive":
            self.bsm_autorevive = !self.bsm_autorevive;
            break;
        case "invisible":
            self.bsm_invisible = !self.bsm_invisible;
            if (self.bsm_invisible)
            {
                self Hide();
            }
            else
            {
                self Show();
            }
            break;
        case "nospread":
            self.bsm_nospread = !self.bsm_nospread;
            if (self.bsm_nospread)
            {
                self SetSpreadOverride(1);
            }
            else
            {
                self ResetSpreadOverride();
            }
            break;
        case "pos_save":
            self.bsm_saved_pos = self.origin;
            self.bsm_saved_angles = self GetPlayerAngles();
            self iprintlnbold("Position saved");
            break;
        case "pos_load":
            if (isdefined(self.bsm_saved_pos))
            {
                self bsm_allow_out_of_map();
                self SetOrigin(self.bsm_saved_pos);
                self SetPlayerAngles(self.bsm_saved_angles);
            }
            else
            {
                self iprintlnbold("No position saved yet");
            }
            break;
        case "sprint":
            self.bsm_sprint = !self.bsm_sprint;
            if (self.bsm_sprint)
            {
                self SetPerk("specialty_unlimitedsprint");
            }
            else
            {
                self UnSetPerk("specialty_unlimitedsprint");
            }
            break;
        case "noclip":
            self bsm_toggle_noclip();
            break;
        case "third":
            self.bsm_third = !self.bsm_third;
            if (self.bsm_third)
            {
                self SetClientThirdPerson(1);
            }
            else
            {
                self SetClientThirdPerson(0);
            }
            break;
        case "tp_cross":
            self bsm_teleport_to_crosshair();
            break;
        case "revive_me":
            self bsm_revive(self);
            break;

        case "points":
            self bsm_points(self, arg);
            break;
        case "points_zero":
            if (self.score > 0)
            {
                self zm_score::minus_to_player_score(self.score);
            }
            break;

        case "maxammo":
            self bsm_max_ammo();
            break;
        case "pap":
            self bsm_pack_a_punch();
            break;
        case "pap_all":
            self bsm_pack_a_punch_all();
            break;
        case "double":
            level.bsm_double = !level.bsm_double;
            break;
        case "keep_perks":
            level.bsm_keep_perks = !level.bsm_keep_perks;
            if (!level.bsm_keep_perks)
            {
                bsm_stop_keeping_perks();
            }
            break;
        case "instakill":
            level.bsm_instakill = !level.bsm_instakill;
            break;
        case "freeze":
            level.bsm_freeze = !level.bsm_freeze;
            if (!level.bsm_freeze)
            {
                zombies = GetAITeamArray(level.zombie_team);
                foreach (zombie in zombies)
                {
                    if (isdefined(zombie) && IsAlive(zombie) && isdefined(zombie.bsm_frozen))
                    {
                        zombie.bsm_frozen = undefined;
                        zombie PathMode("move allowed");
                        zombie.ignoreall = false;
                    }
                }
            }
            break;
        case "zspeed":
            level.bsm_zspeed = level.bsm_zspeed + 1;
            if (level.bsm_zspeed > 3)
            {
                level.bsm_zspeed = 0;
            }
            break;
        case "ztele":
            self bsm_zombies_to_crosshair();
            break;
        case "gravity":
            level.bsm_gravity = !level.bsm_gravity;
            if (level.bsm_gravity)
            {
                SetDvar("bg_gravity", "300");
            }
            else
            {
                SetDvar("bg_gravity", "800");
            }
            break;
        case "all_pap":
            players = GetPlayers();
            foreach (player in players)
            {
                player bsm_pack_a_punch_all();
            }
            break;
        case "all_freeze":
            level.bsm_freeze_players = !level.bsm_freeze_players;
            players = GetPlayers();
            foreach (player in players)
            {
                if (player != self)
                {
                    player.bsm_frozen = level.bsm_freeze_players;
                    player FreezeControls(level.bsm_freeze_players);
                }
            }
            break;
        case "t_god":
            if (isdefined(self.bsm_target) && isdefined(self.bsm_target.bsm_started))
            {
                self.bsm_target.bsm_god = !self.bsm_target.bsm_god;
            }
            break;
        case "t_freeze":
            if (isdefined(self.bsm_target) && isdefined(self.bsm_target.bsm_started))
            {
                self.bsm_target.bsm_frozen = !self.bsm_target.bsm_frozen;
                self.bsm_target FreezeControls(self.bsm_target.bsm_frozen);
            }
            break;
        case "t_pap":
            if (isdefined(self.bsm_target))
            {
                self.bsm_target bsm_pack_a_punch_all();
            }
            break;
        case "give":
            self bsm_give_weapon(arg);
            break;
        case "camo":
            self bsm_paint(arg);
            break;
        case "camo_any":
            self bsm_paint(1 + RandomInt(133));
            break;
        case "set_who":
            self.bsm_set_for_all = !self.bsm_set_for_all;
            break;
        case "set_up":
            self.bsm_set_upgraded = !self.bsm_set_upgraded;
            break;
        case "set":
            count = 2;
            if (arg == "wonder")
            {
                count = 1;
            }
            if (!self.bsm_set_for_all)
            {
                self bsm_hand_out(arg, count, self.bsm_set_upgraded);
                break;
            }
            players = GetPlayers();
            foreach (player in players)
            {
                player bsm_hand_out(arg, count, self.bsm_set_upgraded);
            }
            break;
        case "gum":
            self thread bgb::give(arg);
            break;
        case "place":
            self bsm_allow_out_of_map();
            self SetOrigin(arg);
            break;
        case "headshots":
            level.headshots_only = !(isdefined(level.headshots_only) && level.headshots_only);
            break;
        case "round_pick":
            self.bsm_round = self.bsm_round + arg;
            if (self.bsm_round < 1)
            {
                self.bsm_round = 1;
            }
            if (self.bsm_round > 255)
            {
                self.bsm_round = 255;
            }
            break;
        case "box_cheap":
            bsm_cheap_box();
            break;
        case "box_stays":
            if (GetDvarString("magic_chest_movable") == "0")
            {
                SetDvar("magic_chest_movable", "1");
            }
            else
            {
                SetDvar("magic_chest_movable", "0");
            }
            break;
        case "box_all":
            kinds = bsm_kinds();
            foreach (kind in kinds)
            {
                if (kind == "wonder" || kind == "other")
                {
                    continue;
                }
                weapons = bsm_weapons_of(kind);
                foreach (weapon in weapons)
                {
                    level.zombie_weapons[weapon].is_in_box = true;
                }
            }
            self iprintlnbold("The mystery box now has every gun of this map");
            break;
        case "perk_limit":
            if (level.perk_purchase_limit > 50)
            {
                level.perk_purchase_limit = 4;
            }
            else
            {
                level.perk_purchase_limit = 99;
            }
            break;
        case "time":
            before = bsm_time_scale(level.bsm_time);
            level.bsm_time = level.bsm_time + 1;
            if (level.bsm_time > 3)
            {
                level.bsm_time = 0;
            }
            SetSlowMotion(before, bsm_time_scale(level.bsm_time), 0.3);
            break;
        case "t_menu":
            if (isdefined(self.bsm_target) && isdefined(self.bsm_target.bsm_started) && self.bsm_target != self)
            {
                if (isdefined(self.bsm_target.bsm_may) && self.bsm_target.bsm_may)
                {
                    self.bsm_target bsm_shut_out();
                }
                else
                {
                    self.bsm_target bsm_let_in();
                }
            }
            break;
        // Never leave a player with no weapon at all: some mods end the game
        // for a player in that state.
        case "drop":
            if (self GetWeaponsListPrimaries().size < 2)
            {
                self iprintlnbold("This is your only weapon");
                break;
            }
            weapon = self GetCurrentWeapon();
            if (isdefined(weapon) && weapon != level.weaponNone)
            {
                self DropItem(weapon);
            }
            break;
        case "takeall":
            weapons = self GetWeaponsListPrimaries();
            foreach (weapon in weapons)
            {
                self TakeWeapon(weapon);
            }
            if (isdefined(level.start_weapon) && level.start_weapon != level.weaponNone)
            {
                self bsm_give_weapon(level.start_weapon);
            }
            break;

        case "perks_all":
            self bsm_give_all_perks();
            break;
        case "perks_none":
            perks = bsm_map_perks();
            foreach (perk in perks)
            {
                if (self HasPerk(perk))
                {
                    self notify(perk + "_stop");
                }
            }
            break;
        case "perk":
            if (!self HasPerk(arg))
            {
                self zm_perks::give_perk(arg, false);
            }
            break;

        case "powerup":
            spot = self.origin + VectorScale(AnglesToForward((0, self.angles[1], 0)), 90);
            level thread zm_powerups::specific_powerup_drop(arg, spot);
            break;

        case "killall":
            bsm_kill_all_zombies();
            break;
        case "spawns":
            if (level flag::get("spawn_zombies"))
            {
                level flag::clear("spawn_zombies");
            }
            else
            {
                level flag::set("spawn_zombies");
            }
            break;

        case "round_add":
            level thread bsm_goto_round(level.round_number + arg);
            break;
        case "round_set":
            level thread bsm_goto_round(arg);
            break;

        case "power":
            level thread zm_power::turn_power_on_and_open_doors();
            break;
        case "doors":
            self bsm_open_doors();
            break;
        case "endgame":
            level notify("end_game");
            break;
        case "restart":
            Map_Restart(false);
            break;

        case "all_god":
            level.bsm_god_all = !level.bsm_god_all;
            break;
        case "all_ammo":
            level.bsm_ammo_all = !level.bsm_ammo_all;
            break;
        case "all_points":
            players = GetPlayers();
            foreach (player in players)
            {
                self bsm_points(player, arg);
            }
            break;
        case "all_perks":
            players = GetPlayers();
            foreach (player in players)
            {
                player bsm_give_all_perks();
            }
            break;
        case "all_maxammo":
            players = GetPlayers();
            foreach (player in players)
            {
                player bsm_max_ammo();
            }
            break;
        case "all_revive":
            players = GetPlayers();
            foreach (player in players)
            {
                self bsm_revive(player);
            }
            break;
        case "all_tp":
            players = GetPlayers();
            foreach (player in players)
            {
                if (player != self)
                {
                    player SetOrigin(self.origin);
                }
            }
            break;

        case "save":
            if (bsm_save_game(arg))
            {
                bsm_tell_all(self.name + " saved the game (slot " + arg + ", round " + level.round_number + ")");
            }
            else
            {
                self iprintlnbold("Saving failed");
            }
            break;
        case "load":
            self bsm_menu_close();
            level thread bsm_load_game(arg, self);
            break;
        case "autosave":
            level.bsm_autosave = !level.bsm_autosave;
            break;
        case "t_points":
            if (isdefined(self.bsm_target))
            {
                self bsm_points(self.bsm_target, arg);
            }
            break;
        case "t_perks":
            if (isdefined(self.bsm_target))
            {
                self.bsm_target bsm_give_all_perks();
            }
            break;
        case "t_maxammo":
            if (isdefined(self.bsm_target))
            {
                self.bsm_target bsm_max_ammo();
            }
            break;
        case "t_revive":
            if (isdefined(self.bsm_target))
            {
                self bsm_revive(self.bsm_target);
            }
            break;
        case "t_bring":
            if (isdefined(self.bsm_target))
            {
                self.bsm_target SetOrigin(self.origin);
            }
            break;
        case "t_goto":
            if (isdefined(self.bsm_target))
            {
                self SetOrigin(self.bsm_target.origin);
            }
            break;
        case "t_kick":
            if (isdefined(self.bsm_target) && self.bsm_target != self)
            {
                Kick(self.bsm_target GetEntityNumber());
            }
            break;
    }
}

bsm_points(player, amount)
{
    if (amount >= 0)
    {
        player zm_score::add_to_player_score(amount);
        return;
    }
    take = 0 - amount;
    if (take > player.score)
    {
        take = player.score;
    }
    if (take > 0)
    {
        player zm_score::minus_to_player_score(take);
    }
}

bsm_revive(player)
{
    if (isdefined(player.laststand) && player.laststand)
    {
        player zm_laststand::auto_revive(self);
    }
}

bsm_max_ammo()
{
    weapons = self GetWeaponsList();
    foreach (weapon in weapons)
    {
        self GiveMaxAmmo(weapon);
        self SetWeaponAmmoClip(weapon, weapon.clipSize);
    }
}

// Gives a weapon the way the mystery box does. The game may hand out a
// variant of it (with the player's attachments), so the weapon actually
// given is returned and switched to.
bsm_give_weapon(weapon)
{
    given = self zm_weapons::weapon_give(weapon);
    if (!isdefined(given))
    {
        given = weapon;
    }
    if (self HasWeapon(given))
    {
        self SwitchToWeapon(given);
    }
    return given;
}

bsm_pack_a_punch()
{
    weapon = self GetCurrentWeapon();
    if (!isdefined(weapon) || weapon == level.weaponNone || !zm_weapons::can_upgrade_weapon(weapon))
    {
        self iprintlnbold("This weapon cannot be upgraded");
        return;
    }
    upgraded = zm_weapons::get_upgrade_weapon(weapon);
    self TakeWeapon(weapon);
    return self bsm_give_weapon(upgraded);
}

// Upgrades every weapon the player carries that can be upgraded.
bsm_pack_a_punch_all()
{
    weapons = self GetWeaponsListPrimaries();
    foreach (weapon in weapons)
    {
        if (!isdefined(weapon) || weapon == level.weaponNone || !zm_weapons::can_upgrade_weapon(weapon))
        {
            continue;
        }
        upgraded = zm_weapons::get_upgrade_weapon(weapon);
        self TakeWeapon(weapon);
        self bsm_give_weapon(upgraded);
    }
}

// ------------------------------------------------------------ weapon lists

bsm_kinds()
{
    return StrTok("ar,smg,lmg,shotgun,sniper,pistol,launcher,wonder,other", ",");
}

bsm_kind_name(kind)
{
    switch (kind)
    {
        case "ar": return "Assault rifles";
        case "smg": return "Submachine guns";
        case "lmg": return "Machine guns";
        case "shotgun": return "Shotguns";
        case "sniper": return "Sniper rifles";
        case "pistol": return "Pistols";
        case "launcher": return "Launchers";
        case "wonder": return "Wonder weapons";
    }
    return "Other equipment";
}

bsm_kind(weapon)
{
    if (zm_weapons::is_wonder_weapon(weapon))
    {
        return "wonder";
    }
    if (weapon.isRiotShield || zm_utility::is_offhand_weapon(weapon) || zm_utility::is_melee_weapon(weapon) || zm_utility::is_hero_weapon(weapon))
    {
        return "other";
    }
    name = StrTok(weapon.name, "_")[0];
    switch (name)
    {
        case "ar":
        case "smg":
        case "lmg":
        case "shotgun":
        case "sniper":
        case "pistol":
        case "launcher":
            return name;
    }
    // Workshop maps name their weapons as they like.
    switch (weapon.weapClass)
    {
        case "rifle": return "ar";
        case "smg": return "smg";
        case "mg": return "lmg";
        case "spread": return "shotgun";
        case "pistol": return "pistol";
        case "rocketlauncher": return "launcher";
    }
    return "other";
}

// The weapons of one kind on this map; "mixed" stands for all guns.
bsm_weapons_of(kind)
{
    found = [];
    if (!isdefined(level.zombie_weapons))
    {
        return found;
    }
    weapons = GetArrayKeys(level.zombie_weapons);
    foreach (weapon in weapons)
    {
        if (!isdefined(weapon) || weapon == level.weaponNone)
        {
            continue;
        }
        its = bsm_kind(weapon);
        if (its == kind || (kind == "mixed" && its != "other" && its != "wonder"))
        {
            found[found.size] = weapon;
        }
    }
    return found;
}

// Takes the player's guns and gives `count` others of a kind.
bsm_hand_out(kind, count, upgraded)
{
    left = bsm_weapons_of(kind);
    if (left.size == 0)
    {
        return;
    }
    held = self GetWeaponsListPrimaries();
    foreach (weapon in held)
    {
        self TakeWeapon(weapon);
    }
    for (i = 0; i < count && left.size > 0; i++)
    {
        weapon = left[RandomInt(left.size)];
        rest = [];
        foreach (other in left)
        {
            if (other != weapon)
            {
                rest[rest.size] = other;
            }
        }
        left = rest;
        if (upgraded && zm_weapons::can_upgrade_weapon(weapon))
        {
            weapon = zm_weapons::get_upgrade_weapon(weapon);
        }
        self bsm_give_weapon(weapon);
    }
}

// "zm_bgb_on_the_house" without its first letters, "fire_sale": as words.
bsm_words(name)
{
    words = StrTok(name, "_");
    text = "";
    foreach (word in words)
    {
        if (text != "")
        {
            text = text + " ";
        }
        text = text + word;
    }
    return text;
}

// The names players know; the game's own name for weapons of Workshop maps.
bsm_weapon_name(weapon)
{
    switch (weapon.name)
    {
        case "ar_standard": return "KN-44";
        case "ar_accurate": return "ICR-1";
        case "ar_cqb": return "HVK-30";
        case "ar_damage": return "Man-O-War";
        case "ar_longburst": return "M8A7";
        case "ar_marksman": return "Sheiva";
        case "ar_garand": return "M1 Garand";
        case "ar_galil": return "Galil";
        case "ar_m14": return "M14";
        case "ar_m16": return "M16";
        case "ar_stg44": return "STG-44";
        case "ar_peacekeeper": return "Peacekeeper MK2";
        case "ar_famas": return "FFAR";
        case "ar_an94": return "AN-94";
        case "smg_standard": return "Kuda";
        case "smg_versatile": return "VMP";
        case "smg_capacity": return "Weevil";
        case "smg_fastfire": return "Vesper";
        case "smg_burst": return "Pharo";
        case "smg_longrange": return "Razorback";
        case "smg_ppsh": return "PPSh-41";
        case "smg_mp40": return "HG 40";
        case "smg_mp40_1940": return "MP40";
        case "smg_ak74u": return "AK-74u";
        case "smg_thompson": return "Thompson";
        case "smg_sten": return "Sten";
        case "lmg_light": return "BRM";
        case "lmg_cqb": return "Dingo";
        case "lmg_slowfire": return "Gorgon";
        case "lmg_heavy": return "48 Dredge";
        case "lmg_rpk": return "RPK";
        case "lmg_mg08": return "MG08";
        case "shotgun_pump": return "KRM-262";
        case "shotgun_semiauto": return "205 Brecci";
        case "shotgun_fullauto": return "Haymaker 12";
        case "shotgun_precision": return "Argus";
        case "shotgun_energy": return "Banshii";
        case "sniper_fastsemi": return "Drakon";
        case "sniper_fastbolt": return "Locus";
        case "sniper_powerbolt": return "SVG-100";
        case "pistol_standard": return "MR6";
        case "pistol_burst": return "RK5";
        case "pistol_fullauto": return "L-CAR 9";
        case "pistol_m1911": return "M1911";
        case "pistol_c96": return "Mauser C96";
        case "pistol_revolver38": return "Bloodhound";
        case "launcher_standard": return "XM-53";
        case "ray_gun": return "Ray Gun";
        case "raygun_mark2": return "Ray Gun Mark II";
        case "bowie_knife": return "Bowie knife";
    }
    return bsm_words(weapon.name);
}

// Paints the weapon in the player's hands. It lasts until they get another.
bsm_paint(camo)
{
    if (camo < 0)
    {
        camo = 0;
    }
    if (camo > 138)
    {
        camo = 138;
    }
    self.bsm_camo = camo;
    weapon = self GetCurrentWeapon();
    if (isdefined(weapon) && weapon != level.weaponNone)
    {
        self UpdateWeaponOptions(weapon, self CalcWeaponOptions(camo, 0, 0));
    }
}

// ------------------------------------------------------------------- places

bsm_place(places, name, origin)
{
    // On the ground the zombies walk on, so nobody ends up inside a machine.
    ground = GetClosestPointOnNavMesh(origin, 128, 32);
    if (isdefined(ground))
    {
        place = SpawnStruct();
        place.name = name;
        place.origin = ground;
        places[places.size] = place;
    }
    return places;
}

bsm_places()
{
    places = [];
    if (isdefined(level.chests) && isdefined(level.chest_index) && isdefined(level.chests[level.chest_index]))
    {
        places = bsm_place(places, "Mystery box", level.chests[level.chest_index].origin);
    }
    machines = GetEntArray("pack_a_punch", "script_noteworthy");
    if (machines.size > 0)
    {
        places = bsm_place(places, "Pack-a-Punch", machines[0].origin);
    }
    switches = GetEntArray("use_elec_switch", "targetname");
    if (switches.size > 0)
    {
        places = bsm_place(places, "Power switch", switches[0].origin);
    }
    machines = GetEntArray("zombie_vending", "targetname");
    foreach (machine in machines)
    {
        if (isdefined(machine.script_noteworthy))
        {
            places = bsm_place(places, bsm_perk_name(machine.script_noteworthy), machine.origin);
        }
    }
    return places;
}

// The price of all mystery boxes: 10 points, or what it was before.
bsm_cheap_box()
{
    if (!isdefined(level.chests))
    {
        return;
    }
    level.bsm_cheap_box = !(isdefined(level.bsm_cheap_box) && level.bsm_cheap_box);
    foreach (chest in level.chests)
    {
        if (level.bsm_cheap_box)
        {
            chest.bsm_cost = chest.zombie_cost;
            chest.zombie_cost = 10;
            chest.old_cost = 10;
        }
        else if (isdefined(chest.bsm_cost))
        {
            chest.zombie_cost = chest.bsm_cost;
            chest.old_cost = chest.bsm_cost;
        }
    }
}

bsm_time_scale(index)
{
    switch (index)
    {
        case 1: return 0.75;
        case 2: return 0.5;
        case 3: return 0.25;
    }
    return 1;
}

bsm_time_label(index)
{
    switch (index)
    {
        case 1: return "three quarters";
        case 2: return "half";
        case 3: return "a quarter";
    }
    return "normal";
}

// Moves every living zombie to the spot the player is looking at.
bsm_zombies_to_crosshair()
{
    start = self GetEye();
    end = start + VectorScale(AnglesToForward(self GetPlayerAngles()), 10000);
    trace = BulletTrace(start, end, false, self);
    if (!isdefined(trace["position"]))
    {
        return;
    }
    zombies = GetAITeamArray(level.zombie_team);
    foreach (zombie in zombies)
    {
        if (isdefined(zombie) && IsAlive(zombie))
        {
            zombie ForceTeleport(trace["position"], zombie.angles);
        }
    }
}

// Perks that have a machine on the current map.
bsm_map_perks()
{
    perks = [];
    machines = GetEntArray("zombie_vending", "targetname");
    foreach (machine in machines)
    {
        if (!isdefined(machine.script_noteworthy))
        {
            continue;
        }
        known = false;
        foreach (perk in perks)
        {
            if (perk == machine.script_noteworthy)
            {
                known = true;
            }
        }
        if (!known)
        {
            perks[perks.size] = machine.script_noteworthy;
        }
    }
    return perks;
}

bsm_perk_name(perk)
{
    switch (perk)
    {
        case "specialty_armorvest": return "Juggernog";
        case "specialty_quickrevive": return "Quick Revive";
        case "specialty_fastreload": return "Speed Cola";
        case "specialty_doubletap2": return "Double Tap";
        case "specialty_staminup": return "Stamin-Up";
        case "specialty_deadshot": return "Deadshot Daiquiri";
        case "specialty_additionalprimaryweapon": return "Mule Kick";
        case "specialty_widowswine": return "Widow's Wine";
        case "specialty_electriccherry": return "Electric Cherry";
    }
    return perk;
}

bsm_give_all_perks()
{
    perks = bsm_map_perks();
    foreach (perk in perks)
    {
        if (!self HasPerk(perk))
        {
            self zm_perks::give_perk(perk, false);
        }
    }
}

bsm_kill_all_zombies()
{
    zombies = GetAITeamArray(level.zombie_team);
    foreach (zombie in zombies)
    {
        if (isdefined(zombie) && IsAlive(zombie))
        {
            zombie DoDamage(zombie.health + 666, zombie.origin);
        }
    }
}

bsm_goto_round(target)
{
    if (target < 1)
    {
        target = 1;
    }
    if (target > 255)
    {
        target = 255;
    }
    level.zombie_total = 0;
    zm::set_round_number(target - 1);
    level notify("kill_round");
    wait 1;
    bsm_kill_all_zombies();
}

// Opens every buyable door and clears every debris pile for free.
bsm_open_doors()
{
    names = [];
    names[0] = "zombie_door";
    names[1] = "zombie_airlock_buy";
    names[2] = "zombie_debris";
    foreach (name in names)
    {
        doors = GetEntArray(name, "targetname");
        foreach (door in doors)
        {
            door notify("trigger", self, true);
        }
    }
}

// The game kills a player who is outside the map's playable area, even in
// god mode. Flying and teleporting take players there, so that watch is
// stopped for this player (it starts again when the player respawns).
bsm_allow_out_of_map()
{
    self notify("stop_player_out_of_playable_area_monitor");
}

bsm_teleport_to_crosshair()
{
    self bsm_allow_out_of_map();
    start = self GetEye();
    end = start + VectorScale(AnglesToForward(self GetPlayerAngles()), 10000);
    trace = BulletTrace(start, end, false, self);
    if (isdefined(trace["position"]))
    {
        self SetOrigin(trace["position"]);
    }
}

bsm_toggle_noclip()
{
    self.bsm_noclip = !self.bsm_noclip;
    if (self.bsm_noclip)
    {
        self bsm_allow_out_of_map();
        self thread bsm_noclip_think();
        return;
    }
    self notify("bsm_noclip_off");
    self Unlink();
    if (isdefined(self.bsm_anchor))
    {
        self.bsm_anchor Delete();
    }
}

bsm_noclip_think()
{
    self endon("disconnect");
    self endon("bsm_noclip_off");
    anchor = Spawn("script_origin", self.origin);
    anchor thread bsm_anchor_clean(self);
    self.bsm_anchor = anchor;
    self PlayerLinkTo(anchor);
    for (;;)
    {
        wait 0.05;
        if (self SprintButtonPressed())
        {
            anchor.origin = anchor.origin + VectorScale(AnglesToForward(self GetPlayerAngles()), 40);
        }
    }
}

// Who leaves the server while flying leaves nothing behind.
bsm_anchor_clean(player)
{
    self endon("death");
    player waittill("disconnect");
    self Delete();
}

// ------------------------------------------------------------------ save / load
//
// Saves go into the server's boiii\scriptdata\servermaker folder through
// BOIII's own file functions, one text file per slot:
//
//   BSMSAVE;1
//   map;zm_zod
//   round;12
//   power;1
//   when;1798000000
//   player;<points>;<perk,perk,...|->;<weapon:clip:stock,...|->;<name>
//   id;<id of that player>;<kills>;<headshots>;<downs>;<revives>
//
// Older versions wrote no "id", and do not mind it.
// Doors, quest and easter-egg progress are not saved.

bsm_save_path(slot)
{
    return "servermaker/save_" + slot + ".txt";
}

bsm_tell_all(text)
{
    players = GetPlayers();
    foreach (player in players)
    {
        player iprintlnbold(text);
    }
}

bsm_save_game(slot)
{
    power = 0;
    if (level flag::get("power_on"))
    {
        power = 1;
    }
    data = "BSMSAVE;1\n";
    data = data + "map;" + level.script + "\n";
    data = data + "round;" + level.round_number + "\n";
    data = data + "power;" + power + "\n";
    data = data + "when;" + GetUTC() + "\n";
    players = GetPlayers();
    foreach (player in players)
    {
        data = data + player bsm_save_player_line() + "\n";
    }
    ok = writefile(bsm_save_path(slot), data);
    return isdefined(ok) && ok;
}

bsm_save_player_line()
{
    id = self bsm_id();
    if (id == "")
    {
        id = "-";
    }
    done = bsm_number(self.kills) + ";" + bsm_number(self.headshots) + ";" + bsm_number(self.downs) + ";" + bsm_number(self.revives);
    line = "player;" + self.score + ";" + self bsm_perks_text() + ";" + self bsm_weapons_text() + ";" + self.name;
    return line + "\nid;" + id + ";" + done;
}

bsm_perks_text()
{
    perks = "";
    map_perks = bsm_map_perks();
    foreach (perk in map_perks)
    {
        if (self HasPerk(perk))
        {
            perks = perks + perk + ",";
        }
    }
    if (perks == "")
    {
        return "-";
    }
    return perks;
}

bsm_weapons_text()
{
    weapons = "";
    held = self GetWeaponsListPrimaries();
    foreach (weapon in held)
    {
        if (!isdefined(weapon) || weapon == level.weaponNone)
        {
            continue;
        }
        weapons = weapons + weapon.name + ":" + self GetWeaponAmmoClip(weapon) + ":" + self GetWeaponAmmoStock(weapon) + ",";
    }
    if (weapons == "")
    {
        return "-";
    }
    return weapons;
}

// Reads a save file. Returns undefined if the slot is empty or not a save.
bsm_read_save(slot)
{
    path = bsm_save_path(slot);
    if (!fileexists(path))
    {
        return undefined;
    }
    text = readfile(path);
    if (!isdefined(text))
    {
        return undefined;
    }
    lines = StrTok(text, "\n");
    if (lines.size < 1 || lines[0] != "BSMSAVE;1")
    {
        return undefined;
    }
    save = SpawnStruct();
    save.map = "";
    save.round = 1;
    save.power = 0;
    save.players = [];
    foreach (line in lines)
    {
        f = StrTok(line, ";");
        if (f.size < 2)
        {
            continue;
        }
        if (f[0] == "map")
        {
            save.map = f[1];
        }
        else if (f[0] == "round")
        {
            save.round = Int(f[1]);
        }
        else if (f[0] == "power")
        {
            save.power = Int(f[1]);
        }
        else if (f[0] == "player" && f.size >= 5)
        {
            p = SpawnStruct();
            p.score = Int(f[1]);
            p.perks = f[2];
            p.weapons = f[3];
            name = f[4];
            for (i = 5; i < f.size; i++)
            {
                name = name + ";" + f[i];
            }
            p.name = ToLower(name);
            p.id = "";
            save.players[save.players.size] = p;
        }
        else if (f[0] == "id" && f.size >= 6 && save.players.size > 0)
        {
            p = save.players[save.players.size - 1];
            if (f[1] != "-")
            {
                p.id = f[1];
            }
            p.kills = Int(f[2]);
            p.headshots = Int(f[3]);
            p.downs = Int(f[4]);
            p.revives = Int(f[5]);
        }
    }
    if (save.round < 1)
    {
        save.round = 1;
    }
    return save;
}

// Short description of a slot for the menu.
bsm_slot_text(slot)
{
    save = bsm_read_save(slot);
    if (!isdefined(save))
    {
        return "empty";
    }
    return save.map + ", round " + save.round + ", " + save.players.size + " player(s)";
}

// Loads a save into the running game: round, power, and every player's
// points, weapons and perks (players who join later get theirs when they
// spawn).
bsm_load_game(slot, who)
{
    save = bsm_read_save(slot);
    if (!isdefined(save))
    {
        if (isdefined(who))
        {
            who iprintlnbold("Slot " + slot + " is empty");
        }
        return false;
    }
    if (save.map != level.script)
    {
        if (isdefined(who))
        {
            who iprintlnbold("Slot " + slot + " is a save of " + save.map + ", not this map");
        }
        return false;
    }
    level.bsm_pending = save.players;
    players = GetPlayers();
    foreach (player in players)
    {
        player.bsm_restored = undefined;
        player thread bsm_apply_pending();
    }
    if (save.power == 1 && !level flag::get("power_on"))
    {
        level thread zm_power::turn_power_on_and_open_doors();
    }
    if (save.round != level.round_number)
    {
        if (level flag::get("start_zombie_round_logic"))
        {
            level thread bsm_goto_round(save.round);
        }
        else
        {
            // Before the first round: the game starts its rounds from here.
            zm::set_round_number(save.round);
        }
    }
    if (slot == "auto")
    {
        // This game goes on with it, so it is no other game's autosave.
        level.bsm_autosave_is_ours = true;
    }
    SetDvar("bsm_loaded_save", slot + ";" + save.round);
    bsm_tell_all("Saved game loaded: round " + save.round);
    return true;
}

// Continues from a save when the game starts (set by the host app).
bsm_autoload(slot)
{
    level endon("end_game");
    while (GetPlayers().size == 0)
    {
        wait 1;
    }
    wait 5;
    bsm_load_game(slot, undefined);
}

// Saves to the slot "auto" whenever a new round begins.
bsm_autosave_watch()
{
    level endon("end_game");
    // This starts before the game has a round.
    while (!isdefined(level.round_number))
    {
        wait 1;
    }
    last = level.round_number;
    for (;;)
    {
        wait 2;
        if (!isdefined(level.round_number) || level.round_number == last)
        {
            continue;
        }
        last = level.round_number;
        if (level.bsm_autosave && last > 1 && GetPlayers().size > 0)
        {
            bsm_keep_older_autosave();
            bsm_save_game("auto");
        }
    }
}

// The first autosave of a game would overwrite the one of the game before. So
// that one moves to "old1", and the ones before it to "old2" and "old3".
bsm_keep_older_autosave()
{
    if (isdefined(level.bsm_autosave_is_ours))
    {
        return;
    }
    level.bsm_autosave_is_ours = true;
    save = bsm_read_save("auto");
    // A game that was hardly played would only push out a long one.
    if (!isdefined(save) || save.round < 5 + GetDvarInt("bsm_start_round"))
    {
        return;
    }
    slots = array("old3", "old2", "old1", "auto");
    for (i = 1; i < slots.size; i++)
    {
        if (fileexists(bsm_save_path(slots[i])))
        {
            writefile(bsm_save_path(slots[i - 1]), readfile(bsm_save_path(slots[i])));
        }
    }
}

bsm_apply_pending()
{
    self endon("disconnect");
    if (!isdefined(level.bsm_pending) || isdefined(self.bsm_restored))
    {
        return;
    }
    p = self bsm_find_saved();
    if (isdefined(p))
    {
        p.taken = self bsm_id();
        self.bsm_restored = GetTime();
        self bsm_restore_player(p);
        self iprintlnbold("Your saved points, weapons and perks are back");
    }
}

// What the loaded save holds for this player: whoever has their id. By the
// name if the save is from an older version, or if a friend plays on another
// PC now, as long as the one it belongs to is not here.
bsm_find_saved()
{
    id = self bsm_id();
    me = ToLower(self.name);
    found = undefined;
    foreach (p in level.bsm_pending)
    {
        if (id == "" || p.id != id)
        {
            continue;
        }
        if (isdefined(found) && found.name != p.name)
        {
            // Two people with one id: then it says nothing.
            found = undefined;
            break;
        }
        found = p;
    }
    if (isdefined(found))
    {
        return found;
    }
    foreach (p in level.bsm_pending)
    {
        if (p.name == me && (!isdefined(p.taken) || p.taken == id) && !self bsm_other_has(p.id))
        {
            return p;
        }
    }
    return undefined;
}

// Somebody else in the game has this id, and it is not this player once more:
// after a crash, the one of before stands there until the server gives up.
bsm_other_has(id)
{
    if (id == "")
    {
        return false;
    }
    players = GetPlayers();
    foreach (player in players)
    {
        if (player != self && player bsm_id() == id && ToLower(player.name) != ToLower(self.name))
        {
            return true;
        }
    }
    return false;
}

// ------------------------------------------------------------- coming back

// What this player had when they dropped out of this game.
bsm_remembered()
{
    id = self bsm_id();
    if (id == "" || !isdefined(level.bsm_remembered[id]) || self bsm_other_has(id))
    {
        return undefined;
    }
    return level.bsm_remembered[id];
}

bsm_come_back(before)
{
    self endon("disconnect");
    while (!self bsm_is_alive())
    {
        wait 0.5;
    }
    if (GetDvarString("bsm_set") != "gungame")
    {
        self.bsm_restored = GetTime();
    }
    self bsm_restore_player(before);
    self iprintlnbold("Welcome back! You have what you had before");
    self thread bsm_remember();
}

// Notes what this player has, for when their game crashes or the connection
// breaks. Only when they do something: their game may be gone already, and the
// zombies take what they had. Until the server gives up on them, a button that
// was held then counts as held, and the game itself can move them, or let them
// watch somebody else.
bsm_remember()
{
    self endon("disconnect");
    self notify("bsm_remember");
    self endon("bsm_remember");
    id = self bsm_id();
    if (id == "" || self bsm_other_has(id))
    {
        return;
    }
    p = SpawnStruct();
    p.weapons = "-";
    self bsm_note(p);
    level.bsm_remembered[id] = p;
    angles = self GetPlayerAngles();
    buttons = self bsm_buttons();
    given = bsm_number(self.bsm_given);
    was_alive = false;
    fell = false;
    for (;;)
    {
        wait 0.5;
        turned = DistanceSquared(self GetPlayerAngles(), angles) > 0.01;
        angles = self GetPlayerAngles();
        pressed = self bsm_buttons() != buttons;
        buttons = self bsm_buttons();
        alive = self bsm_is_alive();
        // Points that were given away in the chat must not come back.
        gave = bsm_number(self.bsm_given) != given;
        given = bsm_number(self.bsm_given);
        acted = pressed || gave || (turned && alive && was_alive);
        was_alive = alive;
        if (acted && alive)
        {
            fell = isdefined(self.laststand) && self.laststand;
        }
        // Whoever was still there when they lay on the ground has really died.
        if (acted || (fell && !alive))
        {
            self bsm_note(p);
        }
    }
}

bsm_is_alive()
{
    return isdefined(self.sessionstate) && self.sessionstate == "playing" && IsAlive(self);
}

// A number that is another one as soon as a button is pressed or let go.
bsm_buttons()
{
    buttons = 0;
    if (self AttackButtonPressed())
    {
        buttons += 1;
    }
    if (self UseButtonPressed())
    {
        buttons += 2;
    }
    if (self MeleeButtonPressed())
    {
        buttons += 4;
    }
    if (self AdsButtonPressed())
    {
        buttons += 8;
    }
    if (self JumpButtonPressed())
    {
        buttons += 16;
    }
    if (self SprintButtonPressed())
    {
        buttons += 32;
    }
    return buttons;
}

bsm_note(p)
{
    p.score = self.score;
    p.kills = bsm_number(self.kills);
    p.headshots = bsm_number(self.headshots);
    p.downs = bsm_number(self.downs);
    p.revives = bsm_number(self.revives);
    if (!self bsm_is_alive())
    {
        // They died, and start again with nothing.
        p.perks = "-";
        p.weapons = "-";
        return;
    }
    p.perks = self bsm_perks_text();
    // On the ground, the game takes the weapons away for a while.
    if (!isdefined(self.laststand) || !self.laststand)
    {
        p.weapons = self bsm_weapons_text();
    }
}

// "ar_standard_upgraded+extclip+fmj" back to a weapon, attachments included
// when the game accepts them, otherwise the plain weapon.
bsm_weapon_from_name(full)
{
    bits = StrTok(full, "+");
    weapon = undefined;
    switch (bits.size)
    {
        case 2: weapon = GetWeapon(bits[0], bits[1]); break;
        case 3: weapon = GetWeapon(bits[0], bits[1], bits[2]); break;
        case 4: weapon = GetWeapon(bits[0], bits[1], bits[2], bits[3]); break;
        case 5: weapon = GetWeapon(bits[0], bits[1], bits[2], bits[3], bits[4]); break;
        case 6: weapon = GetWeapon(bits[0], bits[1], bits[2], bits[3], bits[4], bits[5]); break;
    }
    if (!isdefined(weapon) || weapon == level.weaponNone)
    {
        weapon = GetWeapon(bits[0]);
    }
    return weapon;
}

bsm_restore_player(p)
{
    if (isdefined(p.kills))
    {
        self.kills = p.kills;
        self.headshots = p.headshots;
        self.downs = p.downs;
        self.revives = p.revives;
    }
    if (p.score > self.score)
    {
        self zm_score::add_to_player_score(p.score - self.score);
    }
    else if (p.score < self.score)
    {
        self zm_score::minus_to_player_score(self.score - p.score);
    }

    // Perks before weapons: only Mule Kick makes room for a third one.
    if (p.perks != "-")
    {
        perks = StrTok(p.perks, ",");
        foreach (perk in perks)
        {
            if (!self HasPerk(perk))
            {
                self zm_perks::give_perk(perk, false);
            }
        }
    }

    // In the gun game, the kills decide.
    if (GetDvarString("bsm_set") == "gungame")
    {
        return;
    }
    // The saved weapons the server still has (one may be from a mod that is
    // switched off now). If there is none, the player keeps what they hold.
    weapons = [];
    clips = [];
    stocks = [];
    if (p.weapons != "-")
    {
        items = StrTok(p.weapons, ",");
        foreach (item in items)
        {
            parts = StrTok(item, ":");
            weapon = bsm_weapon_from_name(parts[0]);
            if (!isdefined(weapon) || weapon == level.weaponNone || parts.size < 3)
            {
                continue;
            }
            clips[weapons.size] = Int(parts[1]);
            stocks[weapons.size] = Int(parts[2]);
            weapons[weapons.size] = weapon;
        }
    }
    if (weapons.size == 0)
    {
        return;
    }
    held = self GetWeaponsListPrimaries();
    foreach (h in held)
    {
        self TakeWeapon(h);
    }
    for (i = 0; i < weapons.size; i++)
    {
        given = self bsm_give_weapon(weapons[i]);
        self SetWeaponAmmoClip(given, clips[i]);
        self SetWeaponAmmoStock(given, stocks[i]);
    }
}