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
//
// Players 5 to 8 look like one of the four characters of the map.
#using scripts\shared\clientfield_shared;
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
