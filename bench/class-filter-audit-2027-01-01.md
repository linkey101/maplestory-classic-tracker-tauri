# Class-filter audit — Jan 1, 2027

Bruno's report: gear under the wrong class chip in the Item
Finder — Lemona (glove; stats card: Class Magician, Req Lv 15,
Req INT 20) sat under Beginner/Common.

## Root cause

Two classifications existed. The stats card renders the OSMS
client record's own class list (`entry.equip.classes`, via
`itemClassLabel`). The class sub-filters classified from
guide-band evidence only (`itemClassFor`: a build's gear band
claiming the item, a slot's stated required class, weapon
type). Any equip no guide band claimed — most monster-dropped
gear — fell to Common, whatever the client data said. 348 of
the 615 covered equips were filed under a chip set that
disagreed with their own stats card.

## Fix (frontend/src/items.ts)

`itemFilterClasses(entry)` is now the one classification:
an OSMS record's class list when one was matched (the same
field the card renders), guide evidence only for the five
equips with no record. `itemFilterMatch` tests membership,
so a multi-class equip appears under each of its classes;
Beginner/Common matches only equips with no class list.
`itemClassFor` and `itemUsableClasses` read from the same
source. The no-enrichment build (Python-parity tests in
tests/finder.test.ts) is untouched: with no records loaded,
the guide-evidence path reproduces the v0.9.29 counts
exactly.

## Counts (enriched index, as the app builds it)

Chips overlap after the fix (a multi-class equip counts
under each of its classes), so class chips sum past the
category total.

| Filter | Chip | Before | After |
|---|---|---:|---:|
| Weapons (146) | Warrior | 65 | 68 |
| Weapons | Magician | 15 | 14 |
| Weapons | Bowman | 18 | 26 |
| Weapons | Thief | 28 | 41 |
| Weapons | Beginner/Common | 20 | 27 |
| Gear (474) | Warrior | 45 | 99 |
| Gear | Magician | 13 | 83 |
| Gear | Bowman | 37 | 107 |
| Gear | Thief | 35 | 116 |
| Gear | Beginner/Common | 344 | 69 |

## The five equips with no OSMS record

Classified from the best Classic data already in the app —
their guide gear-slot records — and unchanged by the fix:

| Item | Class | Basis |
|---|---|---|
| Black/Green/Yellow Headband | Beginner/Common | Guide shorthand entry for the three colour variants; appears only in the Beginner build's Lv 1-9 band (hat slot), whose req states "Lv 5" and no class; stats W.DEF +6, ACC +1 carry no class stat. |
| Calaf | Magician | Guide slot "Blue Calas / Calaf" in the Magician (Ice/Lightning Standard) build, top slot, req ~Lv 50, INT +10. |
| Doros Robe | Magician | Magician builds' top slot, req Lv 25, INT +5. |
| Moonlight | Magician | Guide slot "Starlight / Moonlight" in the Magician build, top slot, req Lv 40, INT +8. |
| Starlight | Magician | Same slot record as Moonlight. |

## Changed items (348)

Old = the chip the guide-evidence classifier filed the item
under; New = the chip set from its OSMS record (an item now
appears under every class listed).

| Item | Old | New |
|---|---|---|
| Adamantium Knuckle | Beginner/Common | Warrior |
| Bamboo Spear | Warrior | Beginner/Common |
| Bamboo Sword | Warrior | Warrior + Thief |
| Battle Shield | Beginner/Common | Warrior |
| Bazlud | Thief | Warrior + Thief |
| Beginner's Wooden Wand | Magician | Beginner/Common |
| Beige Nitty | Beginner/Common | Magician |
| Beige Plain Robe | Beginner/Common | Magician |
| Black Amoria Skirt | Beginner/Common | Magician |
| Black Amoria Top | Beginner/Common | Magician |
| Black Blue-Lined Shoes | Beginner/Common | Thief |
| Black Dragon Robe | Beginner/Common | Warrior |
| Black Green-Lined Shoes | Beginner/Common | Thief |
| Black Hunter | Beginner/Common | Bowman |
| Black Jangoon Armor | Beginner/Common | Warrior |
| Black Jangoon Skirt | Beginner/Common | Warrior |
| Black Jester | Beginner/Common | Magician |
| Black Magic Shoes | Beginner/Common | Magician |
| Black Maro | Beginner/Common | Bowman |
| Black Sneak Pants | Beginner/Common | Thief |
| Black Split Pants | Beginner/Common | Magician |
| Black Split Skirt | Beginner/Common | Magician |
| Black Steal | Beginner/Common | Thief |
| Black Tube | Warrior | Beginner/Common |
| Black Yellow-Lined Shoes | Beginner/Common | Thief |
| Blade of Harmony | Beginner/Common | Warrior |
| Blood Chaos Robe | Beginner/Common | Magician |
| Blood Fitted Mail | Beginner/Common | Warrior |
| Blood Mesana | Beginner/Common | Magician |
| Blue Amoria Skirt | Beginner/Common | Magician |
| Blue Amoria Top | Beginner/Common | Magician |
| Blue Avenger | Beginner/Common | Thief |
| Blue Basic Boots | Beginner/Common | Magician |
| Blue Burgler | Beginner/Common | Thief |
| Blue Calaf | Beginner/Common | Magician |
| Blue China | Beginner/Common | Thief |
| Blue China Pants | Beginner/Common | Thief |
| Blue Crusader Chainmail | Beginner/Common | Warrior |
| Blue Distinction | Beginner/Common | Bowman |
| Blue Dragon | Beginner/Common | Warrior |
| Blue Duke | Beginner/Common | Warrior |
| Blue Duo | Beginner/Common | Thief |
| Blue Engrit | Beginner/Common | Warrior |
| Blue Flowery Tube | Warrior | Beginner/Common |
| Blue Guiltian | Beginner/Common | Magician |
| Blue Guise | Beginner/Common | Thief |
| Blue Hawkeye | Beginner/Common | Bowman |
| Blue Hunter's Armor | Beginner/Common | Bowman |
| Blue Hunter's Pants | Beginner/Common | Bowman |
| Blue Jangoon Armor | Beginner/Common | Warrior |
| Blue Jester | Beginner/Common | Magician |
| Blue Jewelry Boots | Beginner/Common | Magician |
| Blue Justice Cape | Magician | Beginner/Common |
| Blue Knucklevest Pants | Beginner/Common | Thief |
| Blue Legolia | Beginner/Common | Bowman |
| Blue Legolia Pants | Beginner/Common | Bowman |
| Blue Legolier | Beginner/Common | Bowman |
| Blue Legolier Pants | Beginner/Common | Bowman |
| Blue Loosecap | Beginner/Common | Thief |
| Blue Lumati | Beginner/Common | Bowman |
| Blue Maro | Beginner/Common | Bowman |
| Blue Matty | Beginner/Common | Magician |
| Blue Moon | Beginner/Common | Thief |
| Blue Moon Pants | Beginner/Common | Thief |
| Blue Moon Shoes | Beginner/Common | Magician |
| Blue Moonlight | Beginner/Common | Magician |
| Blue Napoleon | Magician | Beginner/Common |
| Blue Pao | Beginner/Common | Thief |
| Blue Pao Bottoms | Beginner/Common | Thief |
| Blue Pierre Shoes | Beginner/Common | Bowman |
| Blue Piette Pants | Beginner/Common | Bowman |
| Blue Pilfer | Beginner/Common | Thief |
| Blue Pole-Feather Hat | Beginner/Common | Bowman |
| Blue Qi Pao | Beginner/Common | Thief |
| Blue Qi Pao Pants | Beginner/Common | Thief |
| Blue Robin Hat | Beginner/Common | Bowman |
| Blue Seraphis | Beginner/Common | Magician |
| Blue Sergeant | Beginner/Common | Warrior |
| Blue Shark | Beginner/Common | Warrior |
| Blue Shouldermail | Beginner/Common | Warrior |
| Blue Shouldermail Pants | Beginner/Common | Warrior |
| Blue Sky | Beginner/Common | Warrior |
| Blue Sonata | Beginner/Common | Thief |
| Blue Split Piece | Beginner/Common | Magician |
| Blue Starlight | Beginner/Common | Magician |
| Blue Steal | Beginner/Common | Thief |
| Blue Steal Pants | Beginner/Common | Thief |
| Blue Training Shirt | Beginner/Common | Magician |
| Blue Wizard Robe | Beginner/Common | Magician |
| Blue Wizardry Hat | Beginner/Common | Magician |
| Blue Woodsman Boots | Beginner/Common | Bowman |
| Bone Helm | Beginner/Common | Warrior |
| Bronze Crusader Helm | Beginner/Common | Warrior |
| Bronze Football Helmet | Beginner/Common | Warrior |
| Bronze Helmet | Beginner/Common | Warrior |
| Bronze Wolfskin | Beginner/Common | Thief |
| Brown Bamboo Hat | Warrior | Beginner/Common |
| Brown Burgler | Beginner/Common | Thief |
| Brown China | Beginner/Common | Thief |
| Brown China Pants | Beginner/Common | Thief |
| Brown Distinction | Beginner/Common | Bowman |
| Brown Doroness Robe | Beginner/Common | Magician |
| Brown Duo | Beginner/Common | Thief |
| Brown Guiltian | Beginner/Common | Magician |
| Brown Guise | Beginner/Common | Thief |
| Brown Hawkeye | Beginner/Common | Bowman |
| Brown High Boots | Beginner/Common | Warrior |
| Brown Hunter | Beginner/Common | Bowman |
| Brown Jangoon Armor | Beginner/Common | Warrior |
| Brown Jangoon Pants | Beginner/Common | Warrior |
| Brown Jangoon Skirt | Beginner/Common | Warrior |
| Brown Lamelle | Beginner/Common | Warrior |
| Brown Legolia | Beginner/Common | Bowman |
| Brown Legolia Pants | Beginner/Common | Bowman |
| Brown Legolier | Beginner/Common | Bowman |
| Brown Legolier Pants | Beginner/Common | Bowman |
| Brown Loosecap | Beginner/Common | Thief |
| Brown Martial Arts Pants | Beginner/Common | Warrior |
| Brown Matty | Beginner/Common | Magician |
| Brown Moon | Beginner/Common | Thief |
| Brown Moon Pants | Beginner/Common | Thief |
| Brown Moonlight | Beginner/Common | Magician |
| Brown Piettra | Beginner/Common | Bowman |
| Brown Piettra Skirt | Beginner/Common | Bowman |
| Brown Pilfer | Beginner/Common | Thief |
| Brown Robin Hat | Beginner/Common | Bowman |
| Brown Sneak Pants | Beginner/Common | Thief |
| Brown Sonata | Beginner/Common | Thief |
| Brown Starlight | Beginner/Common | Magician |
| Brown Tiberian | Beginner/Common | Thief |
| Brown Training Shirt | Beginner/Common | Magician |
| Brown Winter Hat | Beginner/Common | Bowman |
| Cass | Thief | Warrior + Thief |
| Cat's Eye | Thief | Beginner/Common |
| Dark Brown Sneak Pants | Beginner/Common | Thief |
| Dark Brown Stealer | Beginner/Common | Thief |
| Dark Brown Stealer Pants | Beginner/Common | Thief |
| Dark Burgler | Beginner/Common | Thief |
| Dark Calaf | Beginner/Common | Magician |
| Dark Calas | Beginner/Common | Magician |
| Dark Chaos Robe | Beginner/Common | Magician |
| Dark Distinction | Beginner/Common | Bowman |
| Dark Engrit | Beginner/Common | Warrior |
| Dark Golden Circlet | Beginner/Common | Magician |
| Dark Guiltian | Beginner/Common | Magician |
| Dark Hawkeye | Beginner/Common | Bowman |
| Dark Hunter's Pants | Beginner/Common | Bowman |
| Dark Legolia | Beginner/Common | Bowman |
| Dark Legolia Pants | Beginner/Common | Bowman |
| Dark Legolier | Beginner/Common | Bowman |
| Dark Legolier Pants | Beginner/Common | Bowman |
| Dark Master Sergeant | Beginner/Common | Warrior |
| Dark Matty | Beginner/Common | Magician |
| Dark Moonlight | Beginner/Common | Magician |
| Dark Piette | Beginner/Common | Bowman |
| Dark Piette Pants | Beginner/Common | Bowman |
| Dark Piettra | Beginner/Common | Bowman |
| Dark Piettra Skirt | Beginner/Common | Bowman |
| Dark Pole-Feather Hat | Beginner/Common | Bowman |
| Dark Shadow Pants | Beginner/Common | Thief |
| Dark Shouldermail | Beginner/Common | Warrior |
| Dark Shouldermail Pants | Beginner/Common | Warrior |
| Dark Silver Stealer | Beginner/Common | Thief |
| Dark Silver Stealer Pants | Beginner/Common | Thief |
| Dark Starlight | Beginner/Common | Magician |
| Eloon | Warrior | Warrior + Thief |
| Emerald Fitted Mail | Beginner/Common | Warrior |
| Emergency Rescue Tube | Warrior | Beginner/Common |
| Field Dagger | Thief | Warrior + Thief |
| Fish Spear | Warrior | Beginner/Common |
| Flame Golden Circlet | Beginner/Common | Magician |
| Fork on a Stick | Warrior | Warrior + Bowman + Thief |
| Fusion Mace | Beginner/Common | Warrior + Magician |
| Gold Dragon | Beginner/Common | Warrior |
| Gold Sneak Pants | Beginner/Common | Thief |
| Great Brown Helmet | Beginner/Common | Warrior |
| Green Able Armor Skirt | Beginner/Common | Bowman |
| Green Armine Skirt | Beginner/Common | Magician |
| Green Avelin | Beginner/Common | Bowman |
| Green Avelin Skirt | Beginner/Common | Bowman |
| Green Burgler | Beginner/Common | Thief |
| Green China | Beginner/Common | Thief |
| Green China Pants | Beginner/Common | Thief |
| Green Guise | Beginner/Common | Thief |
| Green Hunter Boots | Beginner/Common | Bowman |
| Green Huntress Pants | Beginner/Common | Bowman |
| Green Jester | Beginner/Common | Magician |
| Green Knucklevest | Beginner/Common | Thief |
| Green Lamelle | Beginner/Common | Warrior |
| Green Legolia | Beginner/Common | Bowman |
| Green Legolia Pants | Beginner/Common | Bowman |
| Green Loosecap | Beginner/Common | Thief |
| Green Lumati | Beginner/Common | Bowman |
| Green Matty | Beginner/Common | Magician |
| Green Paint Brush | Beginner/Common | Warrior + Thief |
| Green Pilfer | Beginner/Common | Thief |
| Green Ramel Skirt | Beginner/Common | Warrior |
| Green Sonata | Beginner/Common | Thief |
| Green Starlight | Beginner/Common | Magician |
| Green Woodsman Boots | Beginner/Common | Bowman |
| Grey Able Armor | Beginner/Common | Bowman |
| Hand Axe | Warrior | Beginner/Common |
| Hardwood Wand | Magician | Beginner/Common |
| Heavy Hammer | Beginner/Common | Warrior |
| Iron Mace | Warrior | Warrior + Magician |
| Ivory Shouldermail | Beginner/Common | Warrior |
| Ivory Shouldermail Pants | Beginner/Common | Warrior |
| Janitor's Mop | Warrior | Warrior + Bowman + Thief |
| Khaki Shadow | Beginner/Common | Thief |
| Khaki Shadow Pants | Beginner/Common | Thief |
| Knuckle Mace | Beginner/Common | Warrior |
| Korean Fan | Thief | Beginner/Common |
| Lemona | Beginner/Common | Magician |
| Long Sword | Warrior | Beginner/Common |
| Mace | Warrior | Warrior + Magician |
| Machete | Warrior | Warrior + Thief |
| Marine Shadow | Beginner/Common | Thief |
| Marine Shadow Pants | Beginner/Common | Thief |
| Maroon Moon | Beginner/Common | Thief |
| Maroon Moon Pants | Beginner/Common | Thief |
| Metal Axe | Warrior | Warrior + Bowman + Thief |
| Metal Wand | Magician | Beginner/Common |
| Monkey Wrench | Warrior | Warrior + Bowman + Thief |
| Oaker Shouldermail Pants | Beginner/Common | Warrior |
| Orange Calaf | Beginner/Common | Magician |
| Orange Calas | Beginner/Common | Magician |
| Orange Golden Circlet | Beginner/Common | Magician |
| Orange Split Piece | Beginner/Common | Magician |
| Pan Lid | Thief | Beginner/Common |
| Pickaxe | Warrior | Warrior + Thief |
| Pink Jester | Beginner/Common | Magician |
| Pink Moon Conehat | Beginner/Common | Magician |
| Pink Qi Pao | Beginner/Common | Thief |
| Pink-Flowered Earrings | Bowman | Beginner/Common |
| Plunger | Warrior | Beginner/Common |
| Pole Arm | Warrior | Warrior + Bowman + Thief |
| Purple Avenger | Beginner/Common | Thief |
| Purple Fairy Skirt | Beginner/Common | Magician |
| Purple Fairy Top | Beginner/Common | Magician |
| Purple Moonlight | Beginner/Common | Magician |
| Purple Shadow | Beginner/Common | Thief |
| Purple Shadow Pants | Beginner/Common | Thief |
| Purple Shivermail | Beginner/Common | Bowman |
| Purple Steal | Beginner/Common | Thief |
| Purple Steal Pants | Beginner/Common | Thief |
| Razor | Thief | Beginner/Common |
| Red Amoria Skirt | Beginner/Common | Magician |
| Red Amoria Top | Beginner/Common | Magician |
| Red Avenger | Beginner/Common | Thief |
| Red Burgler | Beginner/Common | Thief |
| Red Calaf | Beginner/Common | Magician |
| Red Calas | Beginner/Common | Magician |
| Red China | Beginner/Common | Thief |
| Red China Pants | Beginner/Common | Thief |
| Red Cloth Pants | Beginner/Common | Thief |
| Red Distinction | Beginner/Common | Bowman |
| Red Duke | Beginner/Common | Warrior |
| Red Feather Hat | Beginner/Common | Bowman |
| Red Flowery Tube | Warrior | Beginner/Common |
| Red Ghetto Beanie | Beginner/Common | Thief |
| Red Gold Stealer | Beginner/Common | Thief |
| Red Guiltian | Beginner/Common | Magician |
| Red Guise | Beginner/Common | Thief |
| Red Hawkeye | Beginner/Common | Bowman |
| Red Hunter | Beginner/Common | Bowman |
| Red Hunter's Armor | Beginner/Common | Bowman |
| Red Hunter's Pants | Beginner/Common | Bowman |
| Red Huntress Pants | Beginner/Common | Bowman |
| Red Hwarang Shirt | Beginner/Common | Warrior |
| Red Jack Boots | Beginner/Common | Bowman |
| Red Justice Cape | Warrior | Beginner/Common |
| Red Knucklevest | Beginner/Common | Thief |
| Red Knucklevest Pants | Beginner/Common | Thief |
| Red Lamelle | Beginner/Common | Warrior |
| Red Legolia | Beginner/Common | Bowman |
| Red Legolia Pants | Beginner/Common | Bowman |
| Red Legolier | Beginner/Common | Bowman |
| Red Legolier Pants | Beginner/Common | Bowman |
| Red Loosecap | Beginner/Common | Thief |
| Red Lumati | Beginner/Common | Bowman |
| Red Maro | Beginner/Common | Bowman |
| Red Matty | Beginner/Common | Magician |
| Red Moon | Beginner/Common | Thief |
| Red Moon Pants | Beginner/Common | Thief |
| Red Moonlight | Beginner/Common | Magician |
| Red Noel | Beginner/Common | Magician |
| Red Pao | Beginner/Common | Thief |
| Red Pierre Shoes | Beginner/Common | Bowman |
| Red Pilfer | Beginner/Common | Thief |
| Red Pole-Feather Hat | Beginner/Common | Bowman |
| Red Qi Pao | Beginner/Common | Thief |
| Red Salt Shoes | Beginner/Common | Magician |
| Red Sauna Robe | Thief | Beginner/Common |
| Red Sergeant | Beginner/Common | Warrior |
| Red Sergeant Kilt | Beginner/Common | Warrior |
| Red Shadow | Beginner/Common | Thief |
| Red Shadow Pants | Beginner/Common | Thief |
| Red Shouldermail | Beginner/Common | Warrior |
| Red Shouldermail Pants | Beginner/Common | Warrior |
| Red Silky Boots | Beginner/Common | Bowman |
| Red Sonata | Beginner/Common | Thief |
| Red Split | Beginner/Common | Magician |
| Red Starlight | Beginner/Common | Magician |
| Red Steal | Beginner/Common | Thief |
| Red Thief Hood | Beginner/Common | Thief |
| Red Tiberian | Beginner/Common | Thief |
| Red Whip | Warrior | Beginner/Common |
| Red-Lined Kismet | Beginner/Common | Bowman |
| Sai | Thief | Warrior + Thief |
| Sapphire Fitted Mail | Beginner/Common | Warrior |
| Silver / Black Stealer Pants | Beginner/Common | Thief |
| Silver Battle Grieves | Beginner/Common | Warrior |
| Silver Black Stealer | Beginner/Common | Thief |
| Silver Fitted Mail | Beginner/Common | Warrior |
| Silver Leather Hoodwear | Beginner/Common | Bowman |
| Skull Shield | Beginner/Common | Warrior |
| Sky Sneak Pants | Beginner/Common | Thief |
| Spear | Warrior | Warrior + Bowman + Thief |
| Steel Sergeant Kilt | Beginner/Common | Warrior |
| Steel Sharp Helm | Beginner/Common | Warrior |
| Steel Tower Shield | Beginner/Common | Warrior |
| Stinger | Thief | Warrior + Thief |
| Stolen Fence | Thief | Beginner/Common |
| Sword | Warrior | Beginner/Common |
| Triple-Tipped Zamadar | Thief | Warrior + Thief |
| War Hammer | Beginner/Common | Warrior |
| White Bandana | Magician | Beginner/Common |
| White Calaf | Beginner/Common | Magician |
| White Calas | Beginner/Common | Magician |
| White Chaos Robe | Beginner/Common | Magician |
| White Crusader Chainmail | Beginner/Common | Warrior |
| White Doros Robe | Beginner/Common | Magician |
| White Guiltian | Beginner/Common | Magician |
| White Jangoon Pants | Beginner/Common | Warrior |
| White Justice Cape | Bowman | Beginner/Common |
| White Martial Arts Shorts | Beginner/Common | Warrior |
| White Piette | Beginner/Common | Bowman |
| White Piettra | Beginner/Common | Bowman |
| White Split Pants | Beginner/Common | Magician |
| White Wizard Robe | Beginner/Common | Magician |
| Wooden Mallet | Warrior | Warrior + Bowman + Thief |
| Wooden Sword | Warrior | Warrior + Bowman + Thief |
| Wooden Wand | Magician | Beginner/Common |
| Yellow Baseball Cap | Thief | Beginner/Common |
| Yellow Duke | Beginner/Common | Warrior |
| Yellow Engrit | Beginner/Common | Warrior |
| Yellow Jangoon Armor | Beginner/Common | Warrior |
| Yellow Starry Bandana | Thief | Beginner/Common |
