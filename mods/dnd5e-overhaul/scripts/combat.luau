-- Sandboxed Luau combat hook for the FF6 D&D 5e Overhaul
-- Adds Evocation empowerment (+3) to magical damage and +2 bonus on critical hits.
function on_damage_roll(base_damage, is_crit, is_magical)
    local dmg = base_damage
    if is_magical then
        dmg = dmg + 3
    end
    if is_crit then
        dmg = dmg + 2
    end
    return dmg
end
