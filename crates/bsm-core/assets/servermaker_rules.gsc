// Boiii Server Maker - house rules, weapon sets and comforts for Zombies.
//
// Runs on the server only; players need no mod. Everything is switched by
// dvars that Boiii Server Maker writes into the server config:
//   bsm_set            weapon set every player gets: ar, smg, lmg, shotgun, sniper,
//                      pistol, launcher, mixed, roulette or gungame; empty = none
//   bsm_set_upgraded   1 = the weapons of the set are Pack-a-Punched
//   bsm_box            contents of the mystery box: all, set or wonder; empty = normal
//   bsm_box_upgraded   1 = weapons from the box are Pack-a-Punched
//   bsm_box_cheap      1 = the box costs 10 points
//   bsm_box_stays      1 = the box never moves away
//   bsm_no_perk_limit  1 = players can buy every perk of the map
//   bsm_start_round    round a new game starts at
//   bsm_counter        1 = show how many zombies are left
//   bsm_join_at_once   1 = who joins a running game plays at once
//   bsm_catch_up       1 = who joins later gets points for the rounds missed
//   bsm_chat           1 = chat commands for players (!help)
//   bsm_record         the best game on a map so far, for !round: map|round|players,
//                      with ~ for a space
//   bsm_map_vote       1 = players vote for the next map (!map)
//   bsm_vote_maps      how many maps they can vote for
//   bsm_vote_1 ...     those maps: name and title with a | between
//   bsm_vote_by_tool   1 = the server cannot change the map by itself, so
//                      Boiii Server Maker is told and does it
//   bsm_kick_vote      1 = players can vote somebody out (!kick)
//   bsm_trusted        how many people the host trusts, whom nobody can vote out:
//   bsm_trusted_1 ...  their ids, each in all the ways the game may write it
//   bsm_fresh_game     1 = start over when everybody has left
//   bsm_afk_minutes    remove players who do nothing for that long; 0 = never
//   bsm_welcome        text for players who join
//
// Every weapon used here comes from the map that is being played.
#using scripts\shared\flag_shared;
#using scripts\shared\ai\zombie_utility;
#using scripts\zm\_zm;
#using scripts\zm\_zm_score;
#using scripts\zm\_zm_utility;
#using scripts\zm\_zm_weapons;

autoexec function main()
{
    if (isdefined(level.bsm_rules_running))
    {
        return;
    }
    level.bsm_rules_running = true;

    level.bsm_set = GetDvarString("bsm_set");
    level.bsm_set_upgraded = GetDvarInt("bsm_set_upgraded") != 0;
    level.bsm_order = [];
    level.bsm_out = [];
    bsm_read_maps();

    level thread bsm_on_connect();
    level thread bsm_prepare();
    level thread bsm_counter();
    level thread bsm_fresh_game();
    level thread bsm_answer();

    // Lets the host tool confirm that this script was compiled and started.
    SetDvar("bsm_loaded_rules", "1");
}

// ------------------------------------------------------------------ the map

// Changes that need the map's weapons, boxes and perks to be there.
bsm_prepare()
{
    while (!isdefined(level.zombie_weapons) || level.zombie_weapons.size == 0)
    {
        wait 0.2;
    }
    start_round = GetDvarInt("bsm_start_round");
    // A saved game sets its own round.
    if (start_round > 1 && GetDvarString("bsm_autoload") == "" && !level flag::get("start_zombie_round_logic"))
    {
        zm::set_round_number(start_round);
    }
    wait 1;
    foreach (weapon in GetArrayKeys(level.zombie_weapons))
    {
        level.zombie_weapons[weapon].bsm_was_in_box = level.zombie_weapons[weapon].is_in_box;
    }
    bsm_fill_box(GetDvarString("bsm_box"));
    level.bsm_perk_limit = level.perk_purchase_limit;
    if (GetDvarInt("bsm_no_perk_limit") != 0)
    {
        level.perk_purchase_limit = 99;
    }
    level thread bsm_roulette();
    level thread bsm_follow();
    // The boxes are set up a little later than the weapons.
    for (i = 0; i < 30; i++)
    {
        if (GetDvarInt("bsm_box_stays") != 0)
        {
            SetDvar("magic_chest_movable", "0");
        }
        if (GetDvarInt("bsm_box_cheap") != 0)
        {
            bsm_cheap_boxes();
        }
        wait 2;
    }
}

bsm_cheap_boxes()
{
    if (!isdefined(level.chests))
    {
        return;
    }
    foreach (chest in level.chests)
    {
        // While a fire sale is on, the usual price is in old_cost.
        if (!isdefined(chest.bsm_cost) && isdefined(chest.old_cost))
        {
            chest.bsm_cost = chest.old_cost;
        }
        chest.zombie_cost = 10;
        chest.old_cost = 10;
    }
}

bsm_usual_boxes()
{
    if (!isdefined(level.chests))
    {
        return;
    }
    foreach (chest in level.chests)
    {
        if (!isdefined(chest.bsm_cost))
        {
            continue;
        }
        chest.old_cost = chest.bsm_cost;
        // The end of a fire sale sets the price itself.
        if (!isdefined(level.zombie_vars["zombie_powerup_fire_sale_on"]) || !level.zombie_vars["zombie_powerup_fire_sale_on"])
        {
            chest.zombie_cost = chest.bsm_cost;
        }
    }
}

// The host has changed rules while the game runs. What is asked for at the
// moment it is needed (chat commands, welcome text and so on) follows by
// itself.
bsm_follow()
{
    names = StrTok("bsm_set,bsm_set_upgraded,bsm_box,bsm_box_cheap,bsm_box_stays,bsm_no_perk_limit,bsm_map_vote", ",");
    known = [];
    foreach (name in names)
    {
        known[name] = GetDvarString(name);
    }
    last = GetDvarString("bsm_change");
    for (;;)
    {
        wait 1;
        if (GetDvarString("bsm_change") == last)
        {
            continue;
        }
        last = GetDvarString("bsm_change");
        new = [];
        foreach (name in names)
        {
            value = GetDvarString(name);
            new[name] = value != known[name];
            known[name] = value;
        }
        if (new["bsm_set"] || new["bsm_set_upgraded"])
        {
            bsm_new_set();
        }
        if (new["bsm_box"] || (new["bsm_set"] && known["bsm_box"] == "set"))
        {
            bsm_fill_box(known["bsm_box"]);
        }
        if (new["bsm_box_cheap"])
        {
            if (known["bsm_box_cheap"] == "1")
            {
                bsm_cheap_boxes();
            }
            else
            {
                bsm_usual_boxes();
            }
        }
        // The box of this one map never moves.
        if (new["bsm_box_stays"] && level.script != "zm_prototype")
        {
            SetDvar("magic_chest_movable", bsm_word(known["bsm_box_stays"] == "1", "0", "1"));
        }
        if (new["bsm_no_perk_limit"])
        {
            level.perk_purchase_limit = level.bsm_perk_limit;
            if (known["bsm_no_perk_limit"] == "1")
            {
                level.perk_purchase_limit = 99;
            }
        }
        if (new["bsm_map_vote"])
        {
            bsm_read_maps();
        }
    }
}

// "Test the running server" in the window has a new value in bsm_ask.
bsm_answer()
{
    last = GetDvarString("bsm_ask");
    for (;;)
    {
        wait 0.5;
        if (GetDvarString("bsm_ask") != last)
        {
            last = GetDvarString("bsm_ask");
            SetDvar("bsm_answer_rules", last);
        }
    }
}

bsm_word(yes, first, second)
{
    if (yes)
    {
        return first;
    }
    return second;
}

// Everybody who plays gets the weapons of the new set at once. After a set
// was switched off, they keep what they have.
bsm_new_set()
{
    level.bsm_set = GetDvarString("bsm_set");
    level.bsm_set_upgraded = GetDvarInt("bsm_set_upgraded") != 0;
    foreach (player in GetPlayers())
    {
        player.bsm_step = undefined;
        if (level.bsm_set != "" && player bsm_is_playing())
        {
            player.bsm_restored = undefined;
            player bsm_give_set();
        }
    }
    if (level.bsm_set != "")
    {
        bsm_tell_all("The host has chosen other weapons for everybody");
    }
}

bsm_fill_box(contents)
{
    wanted = [];
    weapons = GetArrayKeys(level.zombie_weapons);
    foreach (weapon in weapons)
    {
        level.zombie_weapons[weapon].is_in_box = level.zombie_weapons[weapon].bsm_was_in_box;
    }
    if (contents == "")
    {
        return;
    }
    foreach (weapon in weapons)
    {
        good = false;
        switch (contents)
        {
            case "all":
                good = level.zombie_weapons[weapon].is_in_box || bsm_class(weapon) != "";
                break;
            case "set":
                good = bsm_is_in_set(weapon, level.bsm_set);
                break;
            case "wonder":
                good = level.zombie_weapons[weapon].is_in_box && zm_weapons::is_wonder_weapon(weapon);
                break;
        }
        if (good)
        {
            wanted[wanted.size] = weapon;
        }
    }
    // Never an empty box.
    if (wanted.size == 0)
    {
        return;
    }
    foreach (weapon in weapons)
    {
        level.zombie_weapons[weapon].is_in_box = false;
    }
    foreach (weapon in wanted)
    {
        level.zombie_weapons[weapon].is_in_box = true;
    }
}

// ------------------------------------------------------------------ weapons

// Kind of gun, or "" for everything that is no ordinary gun: grenades,
// knives, shields, special and wonder weapons.
bsm_class(weapon)
{
    if (!isdefined(weapon) || weapon == level.weaponNone || weapon.isRiotShield)
    {
        return "";
    }
    if (zm_utility::is_offhand_weapon(weapon) || zm_utility::is_melee_weapon(weapon) || zm_utility::is_hero_weapon(weapon))
    {
        return "";
    }
    if (zm_weapons::is_wonder_weapon(weapon))
    {
        return "";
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
        case "rifle":
            return "ar";
        case "smg":
            return "smg";
        case "mg":
            return "lmg";
        case "spread":
            return "shotgun";
        case "pistol":
            return "pistol";
        case "rocketlauncher":
            return "launcher";
    }
    return "";
}

bsm_is_in_set(weapon, set)
{
    class = bsm_class(weapon);
    if (class == "")
    {
        return false;
    }
    switch (set)
    {
        case "ar":
        case "smg":
        case "lmg":
        case "shotgun":
        case "sniper":
        case "pistol":
        case "launcher":
            return class == set;
    }
    return true;
}

// The weapons of a set on this map, in a random order.
bsm_weapons_of(set)
{
    found = [];
    weapons = GetArrayKeys(level.zombie_weapons);
    foreach (weapon in weapons)
    {
        if (bsm_is_in_set(weapon, set))
        {
            found[found.size] = weapon;
        }
    }
    for (i = found.size - 1; i > 0; i--)
    {
        other = RandomInt(i + 1);
        swap = found[i];
        found[i] = found[other];
        found[other] = swap;
    }
    return found;
}

// Gives the first weapons of a list and takes the ones held before.
// Does nothing for an empty list, so nobody is left without a weapon.
bsm_hand_out(list, count, upgraded)
{
    if (list.size == 0)
    {
        return;
    }
    before = self GetWeaponsListPrimaries();
    foreach (weapon in before)
    {
        self TakeWeapon(weapon);
    }
    last = undefined;
    for (i = 0; i < count && i < list.size; i++)
    {
        weapon = list[i];
        if (upgraded && zm_weapons::can_upgrade_weapon(weapon))
        {
            weapon = zm_weapons::get_upgrade_weapon(weapon);
        }
        given = self zm_weapons::weapon_give(weapon, false, false, true);
        if (isdefined(given))
        {
            last = given;
        }
    }
    if (isdefined(last) && self HasWeapon(last))
    {
        self SwitchToWeapon(last);
    }
}

bsm_give_set()
{
    if (level.bsm_set == "")
    {
        return;
    }
    // Weapons of a saved game, given back just now, come first.
    if (level.bsm_set != "gungame" && isdefined(self.bsm_restored) && GetTime() - self.bsm_restored < 2000)
    {
        return;
    }
    switch (level.bsm_set)
    {
        case "gungame":
            self bsm_gun_step();
            break;
        case "roulette":
            self bsm_hand_out(bsm_weapons_of("mixed"), 1, level.bsm_set_upgraded);
            break;
        default:
            self bsm_hand_out(bsm_weapons_of(level.bsm_set), 2, level.bsm_set_upgraded);
            break;
    }
}

// Roulette: another weapon for everybody at the start of every round.
bsm_roulette()
{
    last = level.round_number;
    for (;;)
    {
        wait 1;
        if (!isdefined(level.round_number) || level.round_number == last)
        {
            continue;
        }
        last = level.round_number;
        foreach (player in GetPlayers())
        {
            if (level.bsm_set == "roulette" && player bsm_is_playing())
            {
                player bsm_hand_out(bsm_weapons_of("mixed"), 1, level.bsm_set_upgraded);
                player iprintlnbold("New round, new weapon");
            }
        }
    }
}

// Gun game: the next weapon after every 15 kills, the same way for everybody.
// Who is through with all of them keeps the last one, Pack-a-Punched.
bsm_gun_order()
{
    if (level.bsm_order.size == 0)
    {
        kinds = StrTok("pistol,smg,shotgun,ar,lmg,sniper,launcher", ",");
        foreach (kind in kinds)
        {
            weapons = bsm_weapons_of(kind);
            foreach (weapon in weapons)
            {
                level.bsm_order[level.bsm_order.size] = weapon;
            }
        }
    }
    return level.bsm_order;
}

bsm_gun_step()
{
    order = bsm_gun_order();
    if (order.size == 0)
    {
        return;
    }
    step = Int(bsm_number(self.kills) / 15);
    all = step >= order.size;
    if (all)
    {
        step = order.size;
    }
    self.bsm_step = step;
    one = [];
    if (all)
    {
        one[0] = order[order.size - 1];
        self bsm_hand_out(one, 1, true);
        self iprintlnbold("Gun game: ^3all " + order.size + " weapons done!");
        return;
    }
    one[0] = order[step];
    self bsm_hand_out(one, 1, level.bsm_set_upgraded);
    self iprintlnbold("Gun game: weapon " + (step + 1) + " of " + order.size);
}

bsm_gun_watch()
{
    self endon("disconnect");
    for (;;)
    {
        wait 0.5;
        if (level.bsm_set != "gungame" || !self bsm_is_playing() || !isdefined(self.bsm_step))
        {
            continue;
        }
        step = Int(bsm_number(self.kills) / 15);
        if (step > self.bsm_step && self.bsm_step < bsm_gun_order().size)
        {
            self bsm_gun_step();
        }
    }
}

// Pack-a-Punches what a player takes out of the box.
bsm_box_watch()
{
    self endon("disconnect");
    for (;;)
    {
        self waittill("user_grabbed_weapon");
        if (GetDvarInt("bsm_box_upgraded") == 0)
        {
            continue;
        }
        wait 0.2;
        weapon = self GetCurrentWeapon();
        if (!isdefined(weapon) || weapon == level.weaponNone || !zm_weapons::can_upgrade_weapon(weapon))
        {
            continue;
        }
        upgraded = zm_weapons::get_upgrade_weapon(weapon);
        self TakeWeapon(weapon);
        given = self zm_weapons::weapon_give(upgraded, false, false, true);
        if (isdefined(given) && self HasWeapon(given))
        {
            self SwitchToWeapon(given);
        }
    }
}

// ------------------------------------------------------------------ players

bsm_on_connect()
{
    for (;;)
    {
        level waittill("connected", player);
        player thread bsm_player();
    }
}

bsm_player()
{
    self endon("disconnect");
    self.bsm_since = GetTime();
    out = level.bsm_out[self bsm_key()];
    if (isdefined(out) && GetTime() < out)
    {
        wait 1;
        Kick(self GetEntityNumber());
        return;
    }
    self.bsm_played = false;
    self thread bsm_chat();
    self thread bsm_box_watch();
    self thread bsm_afk();
    self thread bsm_gun_watch();
    self thread bsm_join_at_once();
    for (;;)
    {
        self waittill("spawned_player");
        wait 0.6;
        if (!self bsm_is_playing())
        {
            continue;
        }
        if (!self.bsm_played)
        {
            self.bsm_played = true;
            self bsm_first_spawn();
        }
        self bsm_give_set();
    }
}

bsm_first_spawn()
{
    welcome = GetDvarString("bsm_welcome");
    if (welcome != "")
    {
        self iprintlnbold(welcome);
    }
    if (GetDvarInt("bsm_chat") != 0)
    {
        self iprintln("Type ^3!help^7 in the chat for the commands of this server");
    }
    else if (GetDvarInt("bsm_kick_vote") != 0)
    {
        self iprintln("Type ^3!kick^7 in the chat to vote somebody out");
    }
    if (level.bsm_maps.size > 1)
    {
        self iprintln("Type ^3!map^7 in the chat to vote for another map");
    }
    if (GetDvarInt("bsm_catch_up") != 0 && isdefined(level.round_number) && level.round_number > 2)
    {
        points = (level.round_number - 1) * 500;
        if (points > 15000)
        {
            points = 15000;
        }
        if (self.score < points)
        {
            self zm_score::add_to_player_score(points - self.score);
            self iprintln("You joined in round " + level.round_number + " and start with " + points + " points");
        }
    }
}

// The game lets a player who joins a running game wait for the next round.
// Players who died still wait, as always.
bsm_join_at_once()
{
    self endon("disconnect");
    while (!self.bsm_played)
    {
        wait 1;
        if (GetDvarInt("bsm_join_at_once") == 0 || self.sessionstate != "spectator" || !isdefined(self.spectator_respawn) || level.intermission)
        {
            continue;
        }
        wait 1;
        if (!self.bsm_played && self.sessionstate == "spectator")
        {
            self zm::spectator_respawn_player();
        }
    }
}

bsm_is_playing()
{
    return isdefined(self.sessionstate) && self.sessionstate == "playing" && IsAlive(self) && !bsm_is_down(self);
}

bsm_is_down(player)
{
    return isdefined(player.laststand) && player.laststand;
}

bsm_number(value)
{
    if (!isdefined(value))
    {
        return 0;
    }
    return value;
}

// Removes players who do not touch anything, so that others can join.
bsm_afk()
{
    self endon("disconnect");
    idle = 0;
    origin = (0, 0, 0);
    angles = (0, 0, 0);
    for (;;)
    {
        wait 5;
        minutes = GetDvarInt("bsm_afk_minutes");
        now = self GetPlayerAngles();
        // Waiting for the next round is not doing nothing.
        busy = minutes <= 0 || self.sessionstate != "playing" || self AttackButtonPressed() || self UseButtonPressed();
        if (busy || DistanceSquared(self.origin, origin) > 100 || DistanceSquared(now, angles) > 1)
        {
            idle = 0;
            origin = self.origin;
            angles = now;
            continue;
        }
        idle = idle + 5;
        left = minutes * 60 - idle;
        if (left <= 0)
        {
            bsm_tell_all(self.name + " was away and has been removed");
            Kick(self GetEntityNumber());
            return;
        }
        if (left <= 60)
        {
            self iprintlnbold("^1Still there?^7 Move, or you are removed in " + left + " seconds");
        }
    }
}

// --------------------------------------------------------------------- chat

bsm_chat()
{
    self endon("disconnect");
    for (;;)
    {
        self waittill("chat", text);
        if (!isdefined(text) || text == "")
        {
            continue;
        }
        words = StrTok(ToLower(text), " ");
        if (words.size == 0)
        {
            continue;
        }
        if (level.bsm_maps.size > 1 && (words[0] == "!map" || words[0] == "!maps" || words[0] == "!vote"))
        {
            self bsm_vote(words);
            continue;
        }
        if (words[0] == "!kick" && GetDvarInt("bsm_kick_vote") != 0)
        {
            self bsm_vote_out(words);
            continue;
        }
        if (GetDvarInt("bsm_chat") == 0)
        {
            continue;
        }
        switch (words[0])
        {
            case "!help":
                self iprintln("^3!round^7  round, zombies left and the record here");
                self iprintln("^3!stats^7  your kills, headshots and downs");
                self iprintln("^3!players^7  who plays, and their points");
                self iprintln("^3!give^7 NAME POINTS  give some of your points away");
                self iprintln("^3!stuck^7  get free when you are stuck");
                if (level.bsm_maps.size > 1)
                {
                    self iprintln("^3!map^7  choose another map together");
                }
                if (GetDvarInt("bsm_kick_vote") != 0)
                {
                    self iprintln("^3!kick^7 NAME  vote somebody out");
                }
                break;
            case "!round":
                self iprintln("Round " + level.round_number + ", " + bsm_zombies_left() + " zombies left");
                record = StrTok(GetDvarString("bsm_record"), "|");
                if (record.size > 2 && record[0] == level.script)
                {
                    text = "Record on this map: ^3round " + record[1] + "^7 by";
                    foreach (word in StrTok(record[2], "~"))
                    {
                        text = text + " " + word;
                    }
                    self iprintln(text);
                }
                break;
            case "!stats":
                self iprintln("Kills " + bsm_number(self.kills) + ", headshots " + bsm_number(self.headshots) + ", downs " + bsm_number(self.downs));
                break;
            case "!players":
                foreach (player in GetPlayers())
                {
                    self iprintln(player.name + "  " + player.score);
                }
                break;
            case "!give":
                self bsm_give_points(words);
                break;
            case "!stuck":
                self thread bsm_unstick();
                break;
        }
    }
}

bsm_read_maps()
{
    level.bsm_maps = [];
    count = GetDvarInt("bsm_vote_maps");
    if (GetDvarInt("bsm_map_vote") == 0)
    {
        return;
    }
    for (i = 1; i <= count; i++)
    {
        parts = StrTok(GetDvarString("bsm_vote_" + i), "|");
        if (parts.size == 2)
        {
            map = SpawnStruct();
            map.name = parts[0];
            map.title = parts[1];
            level.bsm_maps[level.bsm_maps.size] = map;
        }
    }
}

// "!map" shows the maps, "!map 3" and "!map giant" vote for one.
bsm_vote(words)
{
    if (isdefined(level.bsm_next_map))
    {
        self iprintln("The next map is ^3" + level.bsm_next_map.title);
        return;
    }
    if (words.size < 2)
    {
        self thread bsm_show_maps();
        return;
    }
    number = bsm_find_map(words);
    if (!isdefined(number))
    {
        self iprintln("There is no such map. ^3!map^7 shows the list");
        return;
    }
    map = level.bsm_maps[number - 1];
    if (map.name == level.script)
    {
        self iprintln("You are on this map");
        return;
    }
    self.bsm_vote = number;
    self.bsm_vote_time = GetTime();
    votes = 0;
    players = GetPlayers();
    foreach (player in players)
    {
        // A vote counts for two minutes.
        if (isdefined(player.bsm_vote) && player.bsm_vote == number && GetTime() - player.bsm_vote_time < 120000)
        {
            votes++;
        }
    }
    needed = Int(players.size / 2) + 1;
    if (votes >= needed)
    {
        level thread bsm_change_map(map);
        return;
    }
    bsm_tell_all(self.name + " wants to play ^3" + map.title + "^7 (" + votes + " of " + needed + " votes)");
    bsm_tell_all("Type ^3!map " + number + "^7 in the chat to agree");
}

bsm_find_map(words)
{
    number = Int(words[1]);
    if (words.size == 2 && isdefined(number) && number >= 1 && number <= level.bsm_maps.size)
    {
        return number;
    }
    wanted = words[1];
    for (i = 2; i < words.size; i++)
    {
        wanted = wanted + " " + words[i];
    }
    for (i = 0; i < level.bsm_maps.size; i++)
    {
        map = level.bsm_maps[i];
        if (IsSubStr(ToLower(map.title), wanted) || IsSubStr(map.name, wanted))
        {
            return i + 1;
        }
    }
    return undefined;
}

// Three in a line, and no more lines at once than the screen shows.
bsm_show_maps()
{
    self endon("disconnect");
    self notify("bsm_show_maps");
    self endon("bsm_show_maps");
    self iprintln("Vote for a map, for example ^3!map 2^7:");
    line = "";
    lines = 1;
    for (i = 0; i < level.bsm_maps.size; i++)
    {
        line = line + "^3" + (i + 1) + "^7 " + level.bsm_maps[i].title + "   ";
        if (i % 3 != 2 && i != level.bsm_maps.size - 1)
        {
            continue;
        }
        if (lines == 5)
        {
            wait 6;
            lines = 0;
        }
        self iprintln(line);
        lines++;
        line = "";
    }
}

bsm_change_map(map)
{
    level.bsm_next_map = map;
    foreach (player in GetPlayers())
    {
        player iprintlnbold("The next map is ^3" + map.title + "^7. This game ends in 10 seconds");
    }
    wait 10;
    if (GetDvarInt("bsm_vote_by_tool") != 0)
    {
        writefile("servermaker/next_map.txt", map.name);
    }
    else
    {
        // The rest of the rotation comes after it.
        SetDvar("sv_maprotationcurrent", "gametype zclassic map " + map.name + " " + GetDvarString("sv_maprotationcurrent"));
    }
    level notify("end_game");
}

// "!kick" shows who is here, "!kick rook" and "!kick 3" vote against one. Who
// has more than half of the others against them has to go.
bsm_vote_out(words)
{
    players = GetPlayers();
    if (players.size < 3)
    {
        self iprintln("It takes three players to vote somebody out");
        return;
    }
    if (words.size < 2)
    {
        self iprintln("Vote somebody out by the number, for example ^3!kick " + (players[0] GetEntityNumber() + 1) + "^7:");
        line = "";
        for (i = 0; i < players.size; i++)
        {
            line = line + "^3" + (players[i] GetEntityNumber() + 1) + "^7 " + players[i].name + "   ";
            if (i % 4 == 3 || i == players.size - 1)
            {
                self iprintln(line);
                line = "";
            }
        }
        return;
    }
    who = bsm_find_player(words);
    if (!isdefined(who))
    {
        self iprintln("Who is that? ^3!kick^7 shows the numbers of all players");
        return;
    }
    if (who == self)
    {
        self iprintln("You cannot vote against yourself");
        return;
    }
    if (who bsm_is_trusted())
    {
        self iprintln(who.name + " cannot be voted out");
        return;
    }
    // Two who come together must not throw out whoever was here before.
    if (GetTime() - self.bsm_since < 120000)
    {
        self iprintln("You can vote once you have been here for two minutes");
        return;
    }
    if (isdefined(who.bsm_leaving))
    {
        return;
    }
    self.bsm_against = who bsm_key();
    self.bsm_against_time = GetTime();
    votes = 0;
    names = "";
    foreach (player in players)
    {
        // A vote counts for two minutes.
        if (player != who && isdefined(player.bsm_against) && player.bsm_against == self.bsm_against && GetTime() - player.bsm_against_time < 120000)
        {
            votes++;
            if (names != "")
            {
                names = names + ", ";
            }
            names = names + player.name;
        }
    }
    needed = Int((players.size - 1) / 2) + 1;
    if (votes < needed)
    {
        bsm_tell_all(self.name + " wants ^3" + who.name + "^7 to leave (" + votes + " of " + needed + " votes)");
        bsm_tell_all("Type ^3!kick " + (who GetEntityNumber() + 1) + "^7 in the chat to agree");
        return;
    }
    // Boiii Server Maker tells the host.
    writefile("servermaker/voted_out.txt", who.name + "\n" + names);
    who thread bsm_voted_out();
}

bsm_voted_out()
{
    self endon("disconnect");
    self.bsm_leaving = true;
    // For half an hour, or until the next map.
    level.bsm_out[self bsm_key()] = GetTime() + 1800000;
    bsm_tell_all(self.name + " was voted out");
    self iprintlnbold("The others have voted you out");
    wait 2;
    Kick(self GetEntityNumber());
}

// By the number that "!kick" shows, the whole name, or a part that only one has.
bsm_find_player(words)
{
    wanted = words[1];
    for (i = 2; i < words.size; i++)
    {
        wanted = wanted + " " + words[i];
    }
    found = undefined;
    count = 0;
    foreach (player in GetPlayers())
    {
        name = ToLower(player.name);
        if (name == wanted || "" + (player GetEntityNumber() + 1) == wanted)
        {
            return player;
        }
        if (IsSubStr(name, wanted))
        {
            found = player;
            count++;
        }
    }
    if (count == 1)
    {
        return found;
    }
    return undefined;
}

// Tells players apart, also when they leave and come back.
bsm_key()
{
    id = self GetXuid();
    if (!isdefined(id) || "" + id == "0")
    {
        return "name " + ToLower(self.name);
    }
    return ToLower("" + id);
}

bsm_is_trusted()
{
    id = self bsm_key();
    other = ToLower("" + self GetXuid(1));
    count = GetDvarInt("bsm_trusted");
    for (i = 1; i <= count; i++)
    {
        forms = StrTok(GetDvarString("bsm_trusted_" + i), "|");
        foreach (form in forms)
        {
            if (form == id || form == other)
            {
                return true;
            }
        }
    }
    return false;
}

bsm_give_points(words)
{
    if (words.size < 3)
    {
        self iprintln("Example: ^3!give ali 1000");
        return;
    }
    amount = Int(words[words.size - 1]);
    if (!isdefined(amount) || amount <= 0 || amount > self.score)
    {
        self iprintln("You have " + self.score + " points");
        return;
    }
    wanted = words[1];
    for (i = 2; i < words.size - 1; i++)
    {
        wanted = wanted + " " + words[i];
    }
    foreach (player in GetPlayers())
    {
        if (player != self && IsSubStr(ToLower(player.name), wanted))
        {
            self zm_score::minus_to_player_score(amount);
            player zm_score::add_to_player_score(amount);
            // The menu script remembers what a player has, for when they drop out.
            self.bsm_given = bsm_number(self.bsm_given) + amount;
            self iprintln("You gave " + player.name + " " + amount + " points");
            player iprintlnbold(self.name + " gave you " + amount + " points");
            return;
        }
    }
    self iprintln("Nobody here is called " + wanted);
}

// Puts a stuck player onto free ground close by. They must stand still for
// three seconds, so that it is no way out of a fight.
bsm_unstick()
{
    self endon("disconnect");
    if (isdefined(self.bsm_unstick) || !self bsm_is_playing())
    {
        return;
    }
    self.bsm_unstick = true;
    start = self.origin;
    self iprintln("Stand still for three seconds");
    wait 3;
    if (self bsm_is_playing() && DistanceSquared(self.origin, start) < 100)
    {
        ground = GetClosestPointOnNavMesh(self.origin, 256, 32);
        if (isdefined(ground))
        {
            self SetOrigin(ground);
        }
    }
    else
    {
        self iprintln("You moved");
    }
    wait 20;
    self.bsm_unstick = undefined;
}

bsm_tell_all(text)
{
    foreach (player in GetPlayers())
    {
        player iprintln(text);
    }
}

// --------------------------------------------------------------------- game

bsm_zombies_left()
{
    left = zombie_utility::get_current_zombie_count();
    if (isdefined(level.zombie_total) && level.zombie_total > 0)
    {
        left = left + level.zombie_total;
    }
    return left;
}

bsm_counter()
{
    while (GetDvarInt("bsm_counter") == 0)
    {
        wait 1;
    }
    text = NewHudElem();
    text.horzAlign = "right";
    text.vertAlign = "top";
    text.alignX = "right";
    text.alignY = "top";
    text.x = -20;
    text.y = 20;
    text.fontScale = 1.5;
    text.color = (1, 1, 1);
    text.alpha = 0;
    text.hidewheninmenu = true;
    shown = -1;
    for (;;)
    {
        wait 0.5;
        left = 0;
        if (GetDvarInt("bsm_counter") != 0 && level flag::exists("start_zombie_round_logic") && level flag::get("start_zombie_round_logic"))
        {
            left = bsm_zombies_left();
        }
        if (left == shown)
        {
            continue;
        }
        shown = left;
        text.alpha = 0;
        if (left > 0)
        {
            text SetText("Zombies left: ^3" + left);
            text.alpha = 0.9;
        }
    }
}

// The next players begin in round 1 instead of in the middle of a game that
// others have left.
bsm_fresh_game()
{
    played = false;
    empty = 0;
    for (;;)
    {
        wait 5;
        if (GetPlayers().size > 0)
        {
            played = true;
            empty = 0;
            continue;
        }
        if (GetDvarInt("bsm_fresh_game") == 0)
        {
            empty = 0;
            continue;
        }
        empty = empty + 5;
        if (played && empty >= 60)
        {
            Map_Restart(false);
            return;
        }
    }
}
