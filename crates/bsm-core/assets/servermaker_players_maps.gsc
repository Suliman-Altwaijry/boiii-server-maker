// Boiii Server Maker - single maps with 5 to 8 players.
//
// Runs on the server only; players need no mod. Each function here takes the
// place of one of a map that has values or places for one to four players and
// nothing for more. A map that does not have the function goes on without it.

// Kino der Toten: the places in the teleporter and behind it. A fifth player on
// the pad had none and stayed there, unable to move, for the rest of the game.
detour scripts\zm\zm_theater_teleporter::get_array_spots(name, spots)
{
    for (n = 0; n < 4; n++)
    {
        spots[n] = GetEnt(name + n, "targetname");
    }
    for (n = 4; n < 8; n++)
    {
        if (isdefined(spots[n - 4]))
        {
            spots[n] = SpawnStruct();
            spots[n].origin = spots[n - 4].origin;
            spots[n].angles = spots[n - 4].angles;
        }
    }
    return spots;
}

// Ascension: the flight at the start of the game, on four seats.
detour scripts\zm\zm_cosmodrome_lander::lock_players_intro()
{
    lander = GetEnt("lander", "targetname");
    seats = GetEntArray("zipline_spots", "script_noteworthy");
    lander.riders = 0;
    foreach (player in GetPlayers())
    {
        // The map gives out the last seat first.
        seat = seats[3 - (lander.riders % 4)];
        player PlayerLinkTo(seat, undefined, 0, 180, 180, 180, 180, 1);
        player EnableInvulnerability();
        player.lander = 1;
        lander.riders++;
    }
}

// Der Eisendrache: the armour and health of the Panzersoldat. The map makes
// them grow by a third with each player up to the fourth and then forgets it.
detour scripts\zm\zm_castle_mechz::function_26beb37e(value, limit, factor)
{
    players = GetPlayers().size;
    if (players > 4)
    {
        factor = 1 + (players - 1) * 0.33;
        value = Int(value * factor);
    }
    if (value >= limit * factor)
    {
        value = Int(limit * factor);
    }
    return value;
}

// Zetsubou No Shima: how many enemies of each kind the last fight has at once.
detour scripts\zm\zm_island_takeo_fight::function_b96762d3()
{
    players = level.activeplayers.size;
    if (players > 4)
    {
        players = 4;
    }
    self.var_44da5f74 = self.var_6033a1e7[players];
    self.var_1fcf1bc4 = self.var_ce1421d3[players];
    self.var_fc3dea41 = self.var_2e486eac[players];
    // They count towards the limit of the map: the ones before go, these come.
    if (isdefined(self.var_eca4fee1))
    {
        level.zombie_ai_limit = level.zombie_ai_limit + self.var_eca4fee1;
    }
    self.var_eca4fee1 = self.var_44da5f74 + self.var_1fcf1bc4 + self.var_fc3dea41;
    level.zombie_ai_limit = level.zombie_ai_limit - self.var_eca4fee1;
}

// Gorod Krovi: the most Raz at once.
detour scripts\zm\_zm_ai_raz::function_bcbbda54()
{
    players = level.players.size;
    if (players < 4)
    {
        return players + 1;
    }
    return 4 + Int((players - 3) / 2);
}

// Gorod Krovi: the most Sentinel Drones at once.
detour scripts\zm\_zm_ai_sentinel_drone::function_e4aafac()
{
    players = level.players.size;
    if (players > 6)
    {
        players = 6;
    }
    return players + 2;
}

// Gorod Krovi: when the next Raz and the next Sentinel Drones may come.
detour scripts\zm\zm_stalingrad_zombie::function_8caf1f25(players)
{
    return GetTime() + bsm_pause(players);
}

detour scripts\zm\zm_stalingrad_zombie::function_c7a940c4(players)
{
    return GetTime() + bsm_pause(players);
}

// In milliseconds, as the map has it for up to four players.
bsm_pause(players)
{
    if (players <= 2)
    {
        return 180000;
    }
    if (players == 3)
    {
        return 120000;
    }
    return 90000;
}
