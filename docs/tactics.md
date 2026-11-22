# Units and combat

## Movement, orders and recovery

Units move on a hex board using terrain, roads, railroads, embarkation, borders, stacking and Zone of Control. River crossings and cliffs are edge rules. Canals, bridges and mountain tunnels supply special connections. Readiness, movement and attack allowances renew at activation. Terrain facts and obstacles come from the actor's current or remembered map. An order can discover an obstruction and stop on execution. See [movement outcomes](api-contract.md#drive-a-policy).

Policies can issue immediate movement or standing orders such as Move To, Automate Exploration and defensive orders. Standing orders carry across activations and pause or clear under domain-specific interruption rules. Escort links, transport and formation rules constrain movement and deployment. Eligible units can fortify, wait, recover or disband. Fortify Until Healed for eligible land units and Rest and Repair for naval and religious units wake the unit automatically at full health, and policies can issue Wake sooner. Healing and upgrades check current activity, territory and other unit requirements. [Gathering Storm Movement](https://www.civilopedia.net/en-US/gathering-storm/concepts/movement_1/)

## Recruitment and promotions

Training, purchasing, upgrading and explicit grants each have an acquisition context. Check the installed unit's requirements and replacement family, then local infrastructure, resource, capacity and deployment constraints. A field upgrade needs a valid progression path and pays the resulting currency and resource quote together. Switching city production preserves paid work for its existing commitment. Policies can combine compatible units into Corps, Armies, Fleets and Armadas or recruit eligible formations directly.

Tactical combat distinguishes melee, ranged and bombard attacks. Units with multiple attack modes expose a choice for each supported mode. Strength uses wounds, terrain, promotions, support, Great Person abilities and other applicable modifiers. An explicit combat context supplies opponent-specific effects. The simulator multiplies each cumulative Standard promotion threshold by the Game Speed percentage and rounds down to a minimum of 1 XP. Units stop gaining ordinary experience when they reach the next threshold or have a pending free promotion. After the first promotion, Barbarians and Free Cities generally grant at most 1 XP per fight. Installed definitions govern conditional promotion effects. Damage, path selection, readiness and some promotion effects are approximations.

## Siege and capture

City Centers and eligible defensive districts track inner and outer defenses separately. Defended sites protect stationed units and may have their own ranged shot. Siege checks neighboring hexes for hostile units, Zone of Control and impassable terrain. A nonsieged site can recover inner health during owner settlement. Repair Outer Defenses is a city project that restores damaged outer pools after the required pause in incoming attacks. [Gathering Storm City Combat](https://www.civilopedia.net/en-US/gathering-storm/concepts/combat_9/)

Eligible military entry captures a defeated city or civilian. The policy chooses any required city or civilian disposition before continuing ordinary actions. Capture and liberation update ownership, capital claims and diplomatic consequences. A living city's combat damage, pillaged infrastructure and ownership are distinct state. Defeating a defensive district damages the site and can allow a unit to advance without capturing the city. Pillage and Coastal Raid target infrastructure or exposed buildings and grant their applicable rewards. Repairs use their own workers or city orders.

## Air and nuclear operations

Aircraft use explicit bases and capacity at City Centers, Aerodromes, Airstrips and Aircraft Carriers. Orders include rebase, patrol, return, strikes, strategic bombing and land-unit airlift. Airlift uses owned Airports and legal, visible landings. Airstrips on accessible neutral plots can serve as bases under the shared-capacity rules. Aircraft evacuate or are lost when capacity or access disappears. Alliance access can permit patrols, and bases use their separate access rules. [Civilopedia Air Bases](https://www.civilopedia.net/en-US/gathering-storm/concepts/aircombat_2/) · [Civilopedia Patrols](https://www.civilopedia.net/en-US/gathering-storm/concepts/aircombat_3/)

Fighter patrols and anti-air units can intercept eligible missions. Patrol sight, combat damage and repeated interception each use their own timing. Strategic bombing can damage improvements, districts and buildings. Nuclear projects unlock and stock devices. Launch consumes the relevant inventory and resolves interception, damage, fallout and any diplomatic consequences. Appropriate worker operations can clean fallout. Basing, damage, interception and evacuation use simulator-specific profiles.
