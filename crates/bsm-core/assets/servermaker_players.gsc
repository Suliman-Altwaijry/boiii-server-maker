// Boiii Server Maker - Zombies games for 5 to 8 players.
//
// Runs on the server only; players need no mod. The game itself is made for
// four players and gets in the way of a fifth in these places:
//
//   * It ends the game as soon as a fifth player has spawned.
//   * It tells every player's screen about downs, points and some quest items
//     through fields that exist for the players 1 to 4 only. Writing to a
//     field that does not exist stops the game code that did it, so a fifth
//     player who goes down would never bleed out.
//   * It has start positions for four and puts everybody else onto the first.
//   * The points at the edge of the screen are shown for the players 1 to 4.
//   * It looks up the pause between two zombies, the size of some fights and
//     the places of teleporters in lists that end after the fourth player.
//
// Functions of single maps with the same trouble are replaced in
// servermaker_players_maps.gsc and in the folder of the map.
//
// Players 5 to 8 look like one of the four characters of the map.
#using scripts\codescripts\struct;
#using scripts\shared\clientfield_shared;
#using scripts\shared\flag_shared;
#using scripts\zm\_zm;
#using scripts\zm\_zm_score;

autoexec function main()
{
    if (GetDvarInt("com_maxclients") <= 4 || isdefined(level.bsm_more_players))
    {
        return;
    }
    level.bsm_more_players = true;

    // The fields that exist for the players 0 to 3 and are missing for others.
    level.bsm_no_field = [];
    for (n = 4; n < 18; n++)
    {
        level.bsm_no_field["laststand_update" + n] = true;
        level.bsm_no_field["player" + n + "wearableItem"] = true;
        level.bsm_no_field["player" + n + "hasItem"] = true;
    }

    replacefunc(&zm::player_too_many_players_check, &bsm_no_player_check);
    replacefunc(&clientfield::set, &bsm_field_set);
    replacefunc(&clientfield::get, &bsm_field_get);
    replacefunc(&clientfield::increment, &bsm_field_increment);
    replacefunc(&zm_score::score_cf_increment_info, &bsm_score_info);

    level thread bsm_keep_check_off();
    level thread bsm_on_connect();
    level thread bsm_when_rounds_start();

    // Lets the host tool confirm that this script was compiled and started.
    SetDvar("bsm_loaded_players", "1");
}

// Takes the place of the check that ends games with more than four players.
bsm_no_player_check()
{
}

// The game switches that check on while the map starts, after this script.
bsm_keep_check_off()
{
    for (;;)
    {
        level.player_too_many_players_check = false;
        wait 0.5;
    }
}

bsm_field_set(field, value)
{
    if (self == level)
    {
        if (!isdefined(level.bsm_no_field[field]))
        {
            CodeSetWorldClientField(field, value);
        }
        return;
    }
    CodeSetClientField(self, field, value);
}

bsm_field_get(field)
{
    if (self == level)
    {
        if (isdefined(level.bsm_no_field[field]))
        {
            return 0;
        }
        return CodeGetWorldClientField(field);
    }
    return CodeGetClientField(self, field);
}

bsm_field_increment(field, count)
{
    if (!isdefined(count))
    {
        count = 1;
    }
    if (self == level && isdefined(level.bsm_no_field[field]))
    {
        return;
    }
    for (i = 0; i < count; i++)
    {
        if (self == level)
        {
            CodeIncrementWorldClientField(field);
        }
        else
        {
            CodeIncrementClientField(self, field);
        }
    }
}

// What the game and the maps have set up by the time the first round starts.
bsm_when_rounds_start()
{
    while (!level flag::exists("start_zombie_round_logic"))
    {
        wait 0.05;
    }
    level flag::wait_till("start_zombie_round_logic");
    // After everything else that waited for the same moment.
    waittillframeend;

    // Maps can bring their own function for this pause; it stays in use for up
    // to four players.
    level.bsm_game_spawn_delay = level.func_get_zombie_spawn_delay;
    if (isdefined(level.bsm_game_spawn_delay))
    {
        level.func_get_zombie_spawn_delay = &bsm_spawn_delay;
    }
    // The first power-up for points comes after 500 points for each of up to
    // four players, but after 3000 for each of five.
    for (n = 5; n <= 8; n++)
    {
        level.zombie_vars["zombie_score_start_" + n + "p"] = level.zombie_vars["zombie_score_start_4p"];
    }

    switch (level.script)
    {
        case "zm_castle":
            bsm_more_places("teleport_room_pos");
            bsm_more_places("past_laboratory_telepoints");
            foreach (pad in GetEntArray("trigger_teleport_pad", "targetname"))
            {
                bsm_more_places(pad.target);
            }
            break;
        case "zm_genesis":
            bsm_more_places("teleport_room_pos");
            bsm_more_places("dark_arena_teleport_hijack");
            foreach (pad in GetEntArray("t_teleport_pad_ee", "targetname"))
            {
                bsm_more_places(pad.target);
            }
            level.var_557b53fd = bsm_go_on(level.var_557b53fd, 5);
            break;
        case "zm_stalingrad":
            bsm_more_places("s_dragon_boss_debug_player");
            bsm_more_places("s_nikolai_debug_player");
            bsm_more_places("boss_complete_return_point");
            bsm_boss_lists();
            break;
        case "zm_zod":
            bsm_more_places("margwa_shiny");
            for (n = 4; n < 8; n++)
            {
                bsm_copy_place("ending_igc_exit_" + (n - 4), "ending_igc_exit_" + n);
            }
            break;
        case "zm_theater":
            for (n = 5; n <= 8; n++)
            {
                bsm_copy_place("teleport_room_fx_" + (n - 4), "teleport_room_fx_" + n);
            }
            break;
        case "zm_cosmodrome":
            bsm_lander();
            break;
        default:
            break;
    }
}

// The pause between two zombies in seconds. The game's own function knows one
// to four players and has no value for more.
bsm_spawn_delay(round)
{
    players = level.players.size;
    // Shadows of Evil starts slowly on purpose, for any number of players.
    if (players <= 4 || (level.script == "zm_zod" && round < 5))
    {
        return [[level.bsm_game_spawn_delay]](round);
    }
    // Four players start with 0.67 seconds; the pause gets shorter each round.
    delay = 2.68 / players;
    for (n = 1; n < round && delay > 0.1; n++)
    {
        delay = delay * 0.95;
    }
    if (delay < 0.1)
    {
        delay = 0.1;
    }
    return delay;
}

// Gives players 5 to 8 what a list of the game says for the fourth player.
bsm_go_on(list, first)
{
    if (isdefined(list) && isdefined(list[first - 1]) && !isdefined(list[first]))
    {
        for (n = first; n < first + 4; n++)
        {
            list[n] = list[first - 1];
        }
    }
    return list;
}

// The fights of Gorod Krovi: the numbers of zombies for the dragon and for
// Nikolai, who gets his lists just before his fight.
bsm_boss_lists()
{
    level.var_e66ebd0c = bsm_go_on(level.var_e66ebd0c, 4);
    level.var_8447be11 = bsm_go_on(level.var_8447be11, 4);
    level.var_ce49fa61 = bsm_go_on(level.var_ce49fa61, 4);
    for (;;)
    {
        boss = level.var_cf6e9729;
        if (isdefined(boss))
        {
            boss.var_36fb48d9 = bsm_go_on(boss.var_36fb48d9, 5);
            boss.var_5b7a19fe = bsm_go_on(boss.var_5b7a19fe, 5);
            boss.var_4266e1d4 = bsm_go_on(boss.var_4266e1d4, 5);
            boss.var_ea7d582d = bsm_go_on(boss.var_ea7d582d, 5);
        }
        wait 0.05;
    }
}

// Maps have four places for each thing that moves all players somewhere. This
// adds copies until there are eight. A list can hold places of several kinds.
bsm_more_places(name)
{
    if (!isdefined(name))
    {
        return;
    }
    kinds = [];
    foreach (place in struct::get_array(name, "targetname"))
    {
        kind = "none";
        if (isdefined(place.script_noteworthy))
        {
            kind = place.script_noteworthy;
        }
        if (!isdefined(kinds[kind]))
        {
            kinds[kind] = [];
        }
        kinds[kind][kinds[kind].size] = place;
    }
    foreach (places in kinds)
    {
        for (n = places.size; n < 8; n++)
        {
            bsm_add_place(places[n % places.size], name);
        }
    }
}

bsm_copy_place(from, name)
{
    place = struct::get(from, "targetname");
    if (isdefined(place))
    {
        bsm_add_place(place, name);
    }
}

// A little to the side, as the game does it when somebody stands there.
bsm_add_place(from, name)
{
    place = struct::spawn(from.origin + (16, 16, 0), from.angles);
    place.targetname = name;
    place.script_noteworthy = from.script_noteworthy;
    place struct::init();
}

// The lander of Ascension has four seats and leaves everybody else behind
// while they cannot be hurt. They share a seat instead.
bsm_lander()
{
    seats = GetEntArray("zipline_spots", "script_noteworthy");
    for (;;)
    {
        foreach (player in level.players)
        {
            riding = isdefined(player.lander) && player.lander && player.sessionstate == "playing";
            if (riding && seats.size > 0 && !isdefined(player GetLinkedEnt()))
            {
                player.lander_link_spot = seats[player GetEntityNumber() % seats.size];
                player PlayerLinkToDelta(player.lander_link_spot, undefined, 1, 180, 180, 180, 180, 1);
            }
            if (!riding && isdefined(player.bsm_rode) && player.bsm_rode)
            {
                player bsm_make_room();
            }
            player.bsm_rode = riding;
        }
        wait 0.1;
    }
}

// The small "+10" next to a player's points, for the players the screen shows.
bsm_score_info(name)
{
    if (!isdefined(self.entity_num) || self.entity_num > 3)
    {
        return;
    }
    foreach (player in level.players)
    {
        thread zm_score::wait_score_cf_increment_info(player, "PlayerList.client" + self.entity_num + ".score_cf_" + name);
    }
}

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
    for (;;)
    {
        self waittill("spawned_player");
        wait 0.1;
        self bsm_make_room();
        if (self GetEntityNumber() > 3 && !isdefined(self.bsm_points_text))
        {
            self thread bsm_show_points();
        }
    }
}

// Moves a player who was put onto another one to a free place next to them.
bsm_make_room()
{
    if (!self bsm_is_place_taken(self.origin))
    {
        return;
    }
    start = self.origin;
    for (distance = 48; distance <= 144; distance = distance + 48)
    {
        for (turn = 0; turn < 8; turn++)
        {
            spot = start + VectorScale(AnglesToForward((0, turn * 45, 0)), distance);
            ground = GetClosestPointOnNavMesh(spot, 32, 16);
            if (!isdefined(ground) || abs(ground[2] - start[2]) > 40)
            {
                continue;
            }
            // Nothing in between, so that nobody ends up behind a wall.
            if (!SightTracePassed(start + (0, 0, 40), ground + (0, 0, 40), false, self))
            {
                continue;
            }
            if (!self bsm_is_place_taken(ground))
            {
                self SetOrigin(ground);
                return;
            }
        }
    }
}

bsm_is_place_taken(place)
{
    foreach (player in level.players)
    {
        if (player != self && player.sessionstate == "playing" && DistanceSquared(player.origin, place) < 900)
        {
            return true;
        }
    }
    return false;
}

// The game shows the points of the first four players only, so the others get
// a line of their own.
bsm_show_points()
{
    self endon("disconnect");
    text = NewClientHudElem(self);
    text.horzAlign = "left";
    text.vertAlign = "bottom";
    text.alignX = "left";
    text.alignY = "bottom";
    text.x = 20;
    text.y = -150;
    text.fontScale = 1.6;
    text.color = (1, 0.8, 0.3);
    text.hidewheninmenu = true;
    self.bsm_points_text = text;
    shown = -1;
    for (;;)
    {
        if (isdefined(self.score) && self.score != shown)
        {
            shown = self.score;
            text SetText("Your points: " + shown);
        }
        wait 0.2;
    }
}
