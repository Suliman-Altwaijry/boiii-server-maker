// Boiii Server Maker - Shangri-La with 5 to 8 players.
//
// Runs on the server only; players need no mod. The way to Pack-a-Punch opens
// when a player stands on one stone each. There are four stones, so with a
// fifth player it could never open. Here four players are enough.
//
// This file lies in the folder of the map: BOIII loads it on this map only.
#using scripts\shared\array_shared;
#using scripts\shared\flag_shared;
#using scripts\shared\util_shared;
#using scripts\zm\zm_temple_pack_a_punch;

detour scripts\zm\zm_temple_pack_a_punch::_setup_simultaneous_pap_triggers()
{
    foreach (base in GetEntArray("hanging_base", "targetname"))
    {
        base Delete();
    }
    level flag::wait_till("power_on");
    stones = [];
    for (n = 0; n < 4; n++)
    {
        stones[n] = GetEnt("pap_blocker_trigger" + (n + 1), "targetname");
    }
    // One light each, on the map's own display.
    lights = array(1, 2, 4, 8);
    zm_temple_pack_a_punch::_randomize_pressure_plates(stones);
    array::thread_all(stones, &zm_temple_pack_a_punch::_pap_pressure_plate_move);
    wait 1;
    shown = -1;
    for (;;)
    {
        needed = GetPlayers().size;
        if (needed > 4)
        {
            needed = 4;
        }
        down = 0;
        lit = 0;
        foreach (stone in stones)
        {
            if (stone.plate.active)
            {
                down++;
            }
            if (stone.plate.active || stone.requiredplayers > needed)
            {
                lit = lit + lights[stone.requiredplayers - 1];
            }
        }
        if (shown != down * 16 + lit)
        {
            shown = down * 16 + lit;
            zm_temple_pack_a_punch::_set_num_plates_active(down, lit);
        }
        zm_temple_pack_a_punch::_update_stairs(stones);
        if (down >= needed)
        {
            foreach (stone in stones)
            {
                stone notify("pap_active");
                stone.plate zm_temple_pack_a_punch::_plate_move_down();
            }
            zm_temple_pack_a_punch::_pap_think();
            zm_temple_pack_a_punch::_randomize_pressure_plates(stones);
            array::thread_all(stones, &zm_temple_pack_a_punch::_pap_pressure_plate_move);
            zm_temple_pack_a_punch::_set_num_plates_active(4, 15);
            shown = -1;
            wait 1;
        }
        util::wait_network_frame();
    }
}
