# McMultiPotato: a Minecraft server in Rust on an ESP32

Researched 2026-12-30. Figures marked *(est.)* are calculations or models, not measurements on the board.

## Status

- **Milestone 0: done** (2026-12-30). The core tests pass on the PC and the Rust firmware runs on the board.
- **Milestone 1: done** (2026-12-30). Speed, RAM and stability pass. Wi-Fi drops in earlier long tests are fixed (see step 5 below): the final settings ran for 75 minutes under full load without one.
- **Milestone 2: done** (2026-12-30). A real 26.3 client stayed in the world for over 20 minutes on the PC version and for 10 minutes on the board.
- **Milestone 3: done** (2026-12-30). A real 26.3 client walked around the generated world on the PC version and on the board.
- **Milestone 4: done** (2026-12-30). A real 26.3 client built on the board together with a simulated second player, and everything was still there after the board was unplugged. Two people at once have not been tested yet.
- **Milestone 5: released as v0.4.0** (2026-12-30). All speed targets are met. The 24-hour test with four simulated players ended on 2026-12-31 without a failure.
- **v0.4.1** (2026-12-30) keeps the position of players and corrects the light, see below.
- **v0.4.2** (2026-12-30) keeps what players carry, see below.
- **Milestone 6: the first parts of survival mode are released as v0.5.0** (2026-12-30): mining, crafting, chests, furnaces, farming, and flowing water and lava. All of it works with a real 26.3 client on the board, see below.
- **Animals, fighting and monsters are released as v0.6.0** (2026-12-31). All of it works with a real 26.3 client on the board, except that fights between real players still have to be tried. See below.
- **v0.6.1** (2026-12-31) lets clicks on blocks do what they should: signs, campfires, cakes, note blocks and more. Blocks are placed by the original rules in nearly all cases. All of it works with a real 26.3 client on the board, see below.
- **v0.7.0** (2026-12-31) adds sleeping in beds, bows and things to throw, and TNT. Explosions take less time. All of it works with a real 26.3 client on the board, see below.
- **v0.7.1** (2026-12-31) brings an installer for Windows and Linux, so that nobody needs a compiler to set up a board. It works from both, see below.
- **v0.8.0** (2026-12-31) is about twice as fast where a lot was built. It adds experience and levels, effects, leaves that wither, husks, strays, parched, stonecutters, smithing tables, rain, thunderstorms, more wild plants, fishing, boats, fire, plants and animals in the sea, potions, anvils and grindstones. Items on the ground survive a restart. Simulated players tried most of it on the board, and some of it was tried with a real 26.3 client. See below.
- **v0.8.1** is in progress and not released: the notes from a playtest with two players, among them difficulties, a bar that shows the others, monsters with armour and weapons, spears, a whitelist, the recipe book, wolves, cats, horses, rabbits, foxes, goats, polar bears, all kinds of trees, endermen, witches, hoppers, enchantments, advancements, item frames, paintings, armour stands, jukeboxes, chiseled bookshelves, decorated pots, name tags, leads, signals from levers, buttons and pressure plates, bone meal on nearly all plants, and more wild plants. See below.
- **After that:** the ESP32-S31, as soon as it is here (milestone 8). Milestone 7 is deferred and may never be built.

### What still fits on the current board

Researched on 2026-12-31. What is done since then is no longer in this list. One player can test all of it alone. The compiler setting, the mistakes in placing blocks and the small things that a click does came out of the same research, and are in v0.6.1 below.

All the larger steps from that research are done. Enchanting was the last one. What could come next: more kinds of animals. About 44 KB of the firmware's space are left for that.

**Better on the ESP32-S31:** redstone circuits, caves, the Nether, villagers and minecarts. They need more memory, or they touch everything else.

**Optional, and not part of the releases:** the branch `morse-led` uses the blue LED that many boards have. It shows how the server is doing, and what players write in the chat as Morse code. It takes 0.6 KB of memory and 9 KB of the firmware.

### Notes from the playtest on 2027-01-01

Two players spent 2 hours and 20 minutes on the board at the Linux PC, nearly all of it together. It ran v0.8.0 plus the LED. Their notes, sorted:

| What | Where it stands |
|---|---|
| Keep the inventory after death, sugar cane that is always one block high, kelp farms, players who float above their beds, a bar that shows where the other players are, protection right after joining, easy and hard | **done in v0.8.1**, see below |
| Creepers with confetti instead of damage, leaf litter, too many animals in one place hurt each other, a whitelist, a choice of world seeds | **done in v0.8.1**, see below |
| All ores, as in the original | The eight ores of the Overworld are there, but each only appears once a block next to it is removed. Ores that are visible in caves are for the ESP32-S31 |
| Far terrain with Distant Horizons | Works with the mod in the client, as far as players have explored |
| Granite, diorite, andesite and tuff | Possible in the same way as ores. But everything that appears takes space in the storage |
| Copper that weathers, a recipe book, cats and wolves, advancements | **done in v0.8.1**, see below |
| Hoppers | **done in v0.8.1**, see below |
| Copper golems | a larger step, which may still fit |
| Landscape as in newer versions: higher mountains, fewer small lakes, ravines, large ore veins, amethyst | for the ESP32-S31. Other heights don't match what was built in existing worlds, so this needs a new world |
| Dungeons, mineshafts, trial chambers, villagers | for the ESP32-S31 |
| The right skins | for the ESP32-S31. The server has to get them from Mojang over an encrypted connection, which needs about as much memory as is free here |
| Importing worlds from the original game, Ethernet and power over its cable | for the ESP32-S31 with its SD card |
| Bugs of the original that players like, such as duplicating items | to be decided for each version of Minecraft |

| Measured by the board, which ran for 4 hours and 16 minutes | Result |
|---|---|
| Restarts, and Wi-Fi drops | none |
| 99% of ticks are late by at most | 6 ms |
| The latest tick | 25 ms |
| Used storage | grew from 61 to 393 of 5,888 pages |

### v0.8.1: keeping items after death, fixes from the playtest, and more free memory (in progress)

Not released.

**`/gamerule keep_inventory true` lets everyone keep their items and experience when they die**, like in the original. `false` is the default. The old name `keepInventory` works too, and without `true` or `false` the command says what applies. The rule is stored with the time of day and the difficulty, so it outlasts a restart. Versions before this one take a world with this rule for a peaceful one. A simulated player died with and without it on a board, in a build that also had the LED.

**A bar above the hotbar shows in which directions the other players are**, as in the original. Up to 8 chunks away, clients hear of each block that someone walks, farther away only of the chunk, and beyond 332 blocks only of the direction, in steps of half a degree. Whoever sneaks, is invisible, or wears a carved pumpkin or a head is not on it. `/gamerule locator_bar false` turns it off for everyone. This takes 272 bytes of memory and 2 KB of the firmware. Two simulated players tried it on board 1, and the original client's own code reads the 48 packets that were recorded there. Nobody has looked at it with a real client yet.

**Nothing can hurt players who have just joined**, until 5 seconds after their client has loaded the world, or until they hit someone. In the original, this ends as soon as the world is loaded, and after 3 seconds at the latest. Clients wait for up to 30 seconds, and so does the server now. Simulated players who joined in lava on board 1 were first hurt 5.4 seconds after they had loaded, and after 30 seconds if they never said so. For players who come back to life, the original's rule still applies.

**`/difficulty easy` and `/difficulty hard`** exist besides `peaceful` and `normal`. Without one of them, the command says what applies. These things depend on it, with the original's numbers:

| | Easy | Normal | Hard |
|---|---|---|---|
| A zombie's hit, in half hearts | 2.5 | 3 | 4.5 |
| What the same arrow or explosion does to players, compared to normal | about half | | half as much again |
| Hunger takes players down to | 5 hearts | half a heart | death |
| Skeletons wait between two shots | 2 s | 2 s | 1 s |
| Skeletons aim | badly | better | well |
| Lightning lights fires | no | yes | yes |
| Zombies that are hurt may get help from a new one | no | no | yes |

Fire also spreads more easily the harder it is. Hits of burning zombies and husks last longer on hard, and when the world is old, above all at full moon. The original also counts how long players have been in each place, which nobody remembers here.

**On hard, a few zombies break doors**, and some spiders have an effect that never ends: speed, strength, regeneration or invisibility. How many depends on the age of the world, up to one in ten, but the leaders among zombies always can. It takes them 12 seconds, everybody sees the cracks, and the door drops as an item. Iron doors hold, and so do all doors on easy and normal. On board 1, a door fell to a crowd of zombies after 12 seconds.

**Animals and monsters feel all potions now**, from splashes, clouds and tipped arrows: they get slower or faster, weaker or stronger, lose health or regain it, glow or can't be seen. The undead don't care about poison and regeneration, and spiders not about poison. Each of them can have two effects at a time. Players, animals and monsters with effects are surrounded by coloured swirls.

A simulated player on board 1 lost exactly 2.5, 3 and 4.5 half hearts to zombies, and the board still knew the difficulty after a restart. The rest is tested on the PC, and nobody has played it with a real client yet. All of this takes about 800 bytes of memory and 8 KB of the firmware. Versions before this one take an easy or hard world for a peaceful one.

**Some monsters wear armour or carry a weapon**, by the original's rules:

- **Zombies and husks** have an iron shovel, sword or spear in 1% of all cases, and in 5% on hard. They hit much harder with a shovel or a sword: 6.5 or 8 half hearts instead of 3 on normal. Those with a spear charge, see below.
- **Armour** is for zombies, husks and all kinds of skeletons. It goes from leather over copper, gold, chainmail and iron to the very rare diamond. How many wear some depends on the age of the world: nobody in a new one, 2% on hard, and up to 13% on hard after 60 days. On normal, the first ones appear after 33 days, when the moon is bright. In the original, it also helps when players stay in one place for many hours.
- **It protects them** like it protects players. A helmet also keeps the sun away until it is worn out.
- **Players get more experience** for such a monster, and 8.5% of its things, which are used already. This also corrects how much the bows of skeletons are worn out.

`/time add 64d` lets days pass at once, which is the quickest way to see them. On board 1, 50 of 557 zombies on hard wore armour after 72 days and 31 had a weapon. That takes no more memory and 2 KB of the firmware. Nobody has looked at it with a real client yet. What is missing: monsters that pick up things from the ground, and enchanted things for them.

**Spears do what they are made for** (`rust/core/src/spears.rs`), with the original's rules and the numbers of each material:

- **A click stabs** everyone in a line, from 2 to 4.5 blocks away, or 6.5 in creative mode. It needs the full strength of the arm, and doesn't go through walls.
- **Holding the right button** holds the spear out. What it does then depends on the speed: walking is too slow, running into someone with an iron spear costs them 6 half hearts, and falling or riding a boat on ice costs them more. It also throws them back, and out of their boat from 11 blocks per second on. After 11 seconds the arm is too tired to hurt anyone.
- **Zombies with a spear** run at players from 10 blocks away, go back a few blocks, and run again. After 12 seconds they rest. Each hit costs about 5 half hearts on normal, and more if the player runs towards them.

Two simulated players on board 1 lost 3 half hearts to a stab and 6 to a charge. The original client's own code reads the 68 packets that were recorded there. Nobody has looked at it with a real client yet. This takes 64 bytes of memory and 9 KB of the firmware.

**Copper weathers** by the original's rules (`rust/core/src/copper.rs`): all 15 kinds of things made of it, in three steps, unless they are waxed. Copper waits for younger copper up to 4 blocks away, and old copper around it makes it faster. A single block takes 20 to 30 minutes of playing nearby for each step if nothing is around it, and large roofs take many hours. Both halves of doors and chests change together. Lightning cleans the copper that it strikes and some around it. Axes and honeycombs worked before. All of it is only tested on the PC so far. It takes no more memory and 3 KB of the firmware.

**The recipe book works** (`rust/core/src/book.rs`), in the inventory, at crafting tables and in all furnaces. A click on a recipe brings the ingredients to where they belong, another click adds one more of each, and with the shift key it takes as many as possible. If something is missing, the client shows what belongs where.

- **Everyone knows all recipes from the start.** In the original, players learn them one by one. The server would have to remember that for each player, so this is for the ESP32-S31.
- **Clients get 73 KB about 1,324 recipes** when they join. The board doesn't store this, but writes it out of its tables for crafting, 4 KB at a time. It does so after the first chunks are out, so joining takes as long as before: on board 1, the first chunk arrives after 0.2 s, the recipe book is complete after 1 s, and all chunks are there after 3.1 s.
- A program that uses the original's own code compared all 1,324 with the original's recipes, and there is no difference. Their groups and categories match too. Left out are the recipes that don't work here either, and those of campfires, which the client never shows.

Nobody has looked at it with a real client yet. It takes no more memory and 8 KB of the firmware.

**Wolves and cats belong to players** (`rust/core/src/pets.rs`), with the original's rules and numbers:

- **Wolves live in forests and taigas**, also in worlds that exist, in places where there were no animals before. In taigas they are of the ashen kind, and elsewhere of the woods kind. Wild ones hunt sheep, all of them hunt skeletons, and whoever hits one has all wolves around after them, except in creative mode.
- **Bones tame them**, each with a chance of one in three. They then have 20 hearts instead of 4, follow their owner, and appear next to them when they are more than 12 blocks behind. They bite whoever hurts their owner and whoever their owner hits, but no creepers. Meat heals them, dyes colour their collars, and a click lets them sit or get up.
- **Cats only come out of spawn eggs**, because there are no villages. They run away from players in survival mode who don't hold cod or salmon, which also tame them. Wild ones hunt rabbits. Creepers keep 6 blocks away from cats, and skeletons from wolves.
- **Young ones** belong to the same player. Their collars mix the colours of both parents.
- **Everything about them is stored** in the same six numbers as for other animals. In place of the exact age and direction, they tell who the owner is. Pets always get a place among the 32 animals, and the furthest wild one goes for that. They sit while their owner isn't there. A message tells the owner when one dies.

What is missing: cats that sit on chests, lie on beds and bring gifts, armour for wolves, and all other kinds of wolves.

On board 1, a wolf and a cat were tamed, coloured, and followed a simulated player, and the wolf helped to kill a zombie within 7 seconds. The original client's own code reads everything that was recorded there. With four players, 99% of ticks were late by at most 45 to 48 ms instead of 34 to 38 ms, and a chunk took 3% longer. Nobody has looked at it with a real client yet. It takes 240 bytes of memory and 11 KB of the firmware, which leaves 25 KB.

**Players can make 34 advancements** (`rust/core/src/feats.rs`), all that are possible here and need one thing only. A click on the button in the pause menu or the key `L` shows them, and everyone reads in the chat who has made one.

- **They belong to three tabs:** 12 about the way from the first cobblestone to enchanted things, 12 about adventures such as killing a monster, a shot into the middle of a target or a fall from the top of the world to its bottom, and 10 about plants, animals, fishing, signs and copper.
- **As in the original**, clients see what someone has done and the next two after that, three hard ones give 50 or 100 experience, and the first one of each tab comes without a message.
- **Only one bit for each of them is stored**, with the player. Clients get the names, pictures and places when they can see them, 0.2 KB each. A program makes the table out of the original's data.
- **Two things are simpler:** the advancement for a kill goes to the last player who has hit the animal or monster within 5 seconds, and there is no game rule that turns off the messages.

What is missing: the ones for the Nether, the End, villagers, and trims, and the advancements that need many things, such as visiting all landscapes.

On board 1, a simulated player made 4 of them, another one read the messages, and they were still there after joining again and after a restart. The original client's own code reads all of it. Ticks and chunks take no longer than before. Nobody has looked at it with a real client yet. It takes 544 bytes of memory and 13 KB of the firmware, which leaves 12 KB.

**Small wishes from the playtest:**

- **`/gamerule creeper_confetti true`** lets creepers burst into a small firework that hurts nobody and breaks nothing (`rust/core/src/confetti.rs`). The original doesn't have this rule. **`/gamerule mob_griefing false`** is from the original: explosions of creepers still hurt, but all blocks stay. Zombies leave doors alone then, and sheep the grass.
- **Too many in one place hurt each other**, as in the original: whoever has 24 others around them in the same spot loses 3 hearts again and again, until there are fewer. That goes for animals, monsters and players.
- **`/whitelist on`** lets only players in whose names are on a list, which has space for 16. `off`, `list`, `add <name>` and `remove <name>` work as well (`rust/core/src/whitelist.rs`). Everyone who is online is added when it starts, so that nobody locks themselves out, and an empty list doesn't count. **It is no real protection:** the server can't check names, so whoever knows a name from the list gets in. It keeps out strangers who come across the server.
- **Each world can have a seed of its own.** The installer asks for it when it makes a new world, as a number or any words, and otherwise takes a random one. It is stored with the Wi-Fi details, and `/seed` shows it. The worlds that exist have seed 1 and stay as they are. The same seeds make other landscapes in the original. Worlds with new seeds don't start at the coordinates 0, 0, but up to 1 km away, because all of them look nearly the same there.
- **Leaf litter** lies in forests. It only grows in place of some of the short grass, because anything new would float above holes that players have dug in the worlds that exist. So there is less of it than in the original.

On board 1, a simulated player saw a creeper burst into confetti and another one explode without breaking anything, and a stranger was turned away by the whitelist. The original client's own code can read the packets of the firework. Seeds are only tested on the PC so far, because changing one needs USB. Nobody has looked at any of this with a real client yet. All of it together takes about 100 bytes of memory and 9 KB of the firmware.

**From the playtest:**

- **Nobody floats above their bed any more.** Clients put a player into bed as soon as they hear of it. But they had already heard of the movement to the bed, and added both. Now the bed comes first. A test checks the order, but nobody has looked at it with a real client yet.
- **Wild sugar cane is 2 to 4 blocks high**, mostly 2, as in the original. This also applies to existing worlds.
- **Wild sugar cane and cactuses grow back** after someone has harvested the upper part. Only what is stored can grow, and wild plants are not.
- **Kelp and the three kinds of vines in caves and the Nether grow**, with the chances of the original. Bone meal works on all of them.

Because of the taller plants, making a chunk takes 4.30 instead of 4.23 ms (three and two runs of a minute on board 1, compared with v0.8.0).

**The stack has 5 KB more.** The compiler turns many decisions into lookup tables, and `esp-hal` puts all of them into RAM. Now only those that are needed all the time stay there (`rust/firmware/ld/rwdata_hook.x`): the ones of interrupts, of the network and of the inner loops for making chunks. The others are read from flash.

| Four simulated players on board 1 fly, build and fight for a minute, in alternating runs | v0.8.0 | now |
|---|---|---|
| Free on the stack at the deepest calls | 1.6 KB | 6.6 KB |
| Making a chunk | 4.2 ms | 4.2 ms |
| Average delay of a tick, three runs each | 2.1 ms | 2.0 ms |
| 99% of ticks are late by at most, seven and eight runs | 28 to 39 ms | 32 to 46 ms |
| The latest tick, seven and eight runs | 81 to 155 ms | 76 to 204 ms |
| Size of the firmware | 1,201 KB | 1,201 KB |

The averages are the same. The rare long delays differ more from run to run than between the versions.

**The firmware is 77 KB smaller, because it no longer contains empty memory.** Large areas of memory have starting values, and the firmware has to contain them unless they are all zeros. That now works for all four large ones:

- **The index of the world and the cache for its pages** had only a few other values. The server now writes these when it opens the world. That saved 29 KB.
- **The area for players, animals and everything else, and the one for making chunks** were full of marks for empty places. The compiler takes a value for them that nothing else uses, often the 2 of a yes-or-no field, which can only be 0 or 1. A field with the single value 1 (`rust/core/src/mark.rs`) makes it take 0 instead. That saved 48 KB, and takes 0.4 KB of memory.

Setting up such an area with code while the server starts looked like an easier way, but the compiler built it on the stack first, which is far too small. That doesn't show in tests: the board ran, and overwrote other memory while starting. Now the build fails if one of the last two areas contains anything but zeros.

**Another 57 KB are gone, because only the work on chunks is still compiled for speed** (`rust/firmware/Cargo.toml`). Two runs of a minute each on board 1 with four players:

| | Everything for speed | Everything for size | Only chunks for speed |
|---|---|---|---|
| Size of the firmware | 1,236 KB | 1,142 KB | 1,179 KB |
| Making a chunk | 4.25 ms | 4.64 ms | 4.25 ms |
| 99% of ticks are late by at most | 36 and 37 ms | 34 and 41 ms | 38 and 39 ms |

**39 KB more are gone, because the land is a crate of its own now** (`rust/land`): the landscape, and how chunks of it are made and compressed. Only this crate is still compiled for speed, and the rest of the game for size. Two runs of a minute each on board 1 with four players, and one with everything for size:

| | The whole game for speed | Only the land for speed | Everything for size |
|---|---|---|---|
| Size of the firmware | 1,269 KB | 1,230 KB | 1,225 KB |
| Making a chunk | 4.23 and 4.23 ms | 4.40 and 4.41 ms | 4.90 ms |
| 99% of ticks are late by at most | 53 and 42 ms | 47 and 52 ms | 45 ms |

Marking single functions as fast ones (`#[optimize(speed)]`) was not enough: the compiler still didn't unroll their loops.

**Endermen come at night** (`rust/core/src/endermen.rs`), one for about 40 other monsters, as in the original.

- **Whoever looks into their eyes** for a quarter of a second makes them angry, up to 64 blocks away. They stand still as long as someone looks at them, and come as soon as nobody does. A carved pumpkin on the head helps.
- **They appear somewhere else in an instant:** when an arrow or a snowball comes their way, which never hits them, when they get hurt by something that nobody is to blame for, when someone looks at them from close by, and to come closer. They need a place with solid ground, enough space and no water.
- **Water and rain hurt them.** By day, they give up after half a minute and leave.
- **They carry blocks around** and put them down somewhere else, unless `/gamerule mob_griefing false` forbids it. Those that carry something don't vanish, and whoever kills one gets the block. They also drop ender pearls.

On board 1, a simulated player was hit by one as soon as they looked away from it, and another one picked up sand, which both players saw. The original client's own code reads everything that was recorded there. With four players, 99% of ticks were late by at most 31 ms. Nobody has looked at it with a real client yet. It takes no memory and 3 KB of the firmware, which leaves 38 KB.

**Witches come too** (`rust/core/src/witches.rs`), one for about 80 other monsters.

- **They throw a potion every 3 seconds:** slowness from afar, then poison, then harming, and sometimes weakness from close by. Everyone in the chat reads who it was when a player dies of it. That now also works for potions that players throw, and like in the original, these throw others back and shields don't help.
- **They drink** healing, fire resistance, water breathing or swiftness when that helps them, and stand still for 1.6 seconds meanwhile. Magic hurts them only 15% as much as others.
- **They leave** redstone, and some of what potions are made of.

On board 1, a witch threw 4 potions at a simulated player and drank in between. The original client's own code reads everything that was recorded there. With four players, 99% of ticks were late by at most 44 ms. Nobody has looked at it with a real client yet. It takes no memory and 3 KB of the firmware, which leaves 35 KB.

**Hoppers move items** (`rust/core/src/hoppers.rs`), with the rules and the speed of the original: one item every 8 ticks.

- **They collect** what lies on them, and empty the container above them. They fill the one they point at: chests, double chests, barrels, furnaces, brewing stands, composters and other hoppers. What goes where depends on the side, so fuel comes from the side and food from above, as in the original.
- **Whoever has such a container open** sees each item come and go.
- **32 of them can work at the same time**, and only within 10 chunks of a player. Whoever opens one more reads that there are too many. Its contents are safe, and it starts to work when another one is gone and somebody opens it again.
- **A signal stops them**, such as that of a lever. They don't reach into ender chests, like in the original.

Each item that moves is stored at once, so nearly nothing gets lost when the power goes out. That writes about 1.7 KB per second with 32 hoppers that never rest, or 21 bytes for each item. The storage has 368 blocks of 4 KB that can each be erased about 100,000 times, so it would last for about two years of that, day and night. Hoppers with nothing to do write nothing.

On board 1, 32 hoppers moved 8,192 items from 16 chests into 16 others, with a restart in between, and none was missing. 99% of ticks were late by at most 39 ms meanwhile, and by 38 ms with four players and no hoppers. The original client's own code reads everything that was recorded there. Nobody has looked at it with a real client yet. They take 0.5 KB of memory and 9 KB of the firmware.

**Items can be special** (`rust/core/src/enchantments.rs`, `extras.rs` and `tables.rs`): they have enchantments, a name, and a repair cost that grows with each use of an anvil.

- **Enchanting tables** make the same three offers as the original for the same item, bookshelves and seed. They take lapis lazuli and levels, and the seed belongs to the player, so nobody can get other offers by putting the item in again.
- **Anvils** repair, combine, rename and add books. **Grindstones** take enchantments away and give experience for them.
- **`/enchant @s <name> [level]`** and the creative inventory work too. What is special survives in chests, on the ground and after a restart.
- **An item only holds a number.** What it stands for is in a table in the storage that has space for 4,095 different combinations, half of them with enchantments. Equal items share one. Nothing is ever removed from the table. If it is full, tables refuse to make something new and say so.
- **Names** are cut off after 67 bytes, which is enough for the original's 50 characters unless many of them are not English letters.

Two programs compared this with the original game's own code. 22,320 enchantments in tables for all 93 items were the same. Of 20,000 random pairs in anvils and grindstones, one was different: a stack of 62 items in creative mode with a book whose enchantments exclude each other, where the original goes through them in no fixed order.

On board 1, a simulated player enchanted a pickaxe, a helmet and five books, made a sword with a name in an anvil and ground it. The original client's own code reads everything that was recorded there. 99% of ticks were late by at most 39 ms with four players. Nobody has looked at it with a real client yet. It takes 2 KB of memory and 13 KB of the firmware. The buffer for sending is now in memory that only the bootloader used before, so there is more left for the stack than before.

**Enchantments do something** (`rust/core/src/charms.rs`). The numbers are those in the original's data files.

- **Armour:** protection of all kinds, feather falling, thorns, respiration, aqua affinity, depth strider, swift sneak and soul speed. Frost walker lets players stand on magma, but doesn't freeze water yet.
- **Weapons:** sharpness, smite, bane of arthropods, knockback, fire aspect, sweeping edge, looting, and lunge for spears.
- **Bows and rods:** power, punch, flame, infinity, lure and luck of the sea. Bows, rods and books from the water are enchanted now.
- **Tools:** efficiency, silk touch and fortune. Without silk touch, ice leaves water behind.
- **Everything else:** unbreaking, mending, and the two curses.

Only what matters all the time is kept in memory, 72 bytes for each player. The rest is read from the storage at the moment when a weapon hits or a tool breaks something, and only for enchanted things.

17 new tests check this. The four random players below now also wear and use enchanted things, and 180 more games of theirs ended without a mistake. On board 1, two simulated players hit, shot and stabbed each other, mined, and ran over soul sand. 99% of ticks were late by at most 33 ms with four players. It takes 17 KB of the firmware. Nobody has looked at it with a real client yet.

**Drowned and tridents** (`rust/core/src/drowned.rs`, `rust/core/src/tridents.rs`):

- **Drowned come out of the deep sea** where it is dark. They walk on the ground of the sea, or swim: after players in the water, and up to the surface at night. Then they look for a beach. By day, they leave everyone alone who isn't in the water, and those on land go back.
- **Zombies that stay under water for 45 seconds turn into drowned**, and husks into zombies. They shake for the last 15 seconds.
- **Some carry something:** a trident, which they throw every 2 seconds, a fishing rod, or a shell, which they always drop. Drowned also drop copper ingots.
- **Players throw tridents** and fetch them again. Nobody else can take one as long as its owner is there.
- **All their enchantments work:** loyalty lets a trident fly back, riptide throws the player instead while in water or rain, channeling calls lightning in a thunderstorm, and impaling hurts animals of the sea more.

22 new tests check this, and 180 more games of the random players below, 17 hours of playing in total, ended without a mistake. On board 1, a simulated player threw a plain trident and an enchanted one at another player. The second one came back each time and called lightning in the storm, and a spin with a third one hit as well. At night, 9 drowned swam in the sea around them. The original client's own code reads everything that was recorded there. With four players, 99% of ticks were late by at most 37 ms. It takes 9 KB of the firmware. Nobody has looked at it with a real client yet.

What is missing: ruins of the sea, drowned in rivers, and turtles, whose eggs they would trample.

**Crossbows, maces and totems** (`rust/core/src/crossbows.rs`, `rust/core/src/maces.rs`):

- **Crossbows** take 1.25 seconds to load, stay loaded, also after a restart, and shoot with one click. They take all kinds of arrows. Others see whether one is loaded.
- **Their enchantments:** quick charge, multishot with three arrows at once, and piercing, whose arrows go through several targets and through shields.
- **Maces** hurt more the further their owner has fallen, and throw back everyone around. The blow ends the fall without harm.
- **Their enchantments:** density, breach, which lets more through armour, and wind burst, which throws the player back up.
- **A totem of undying** in one of the hands saves a life, but not from the void.

Maces and totems only exist in creative mode, because the places where players find them are missing. Others now also see the glow of enchanted things that someone holds or wears.

18 new tests check this, and the original client's own code reads everything that two simulated players were told on board 1 while they tried all of it. With four players, 99% of ticks were late by at most 34 ms. It takes 8 KB of the firmware. Nobody has looked at it with a real client yet.

What is missing: crossbows don't shoot fireworks, and wind doesn't open doors.

**Golems** (`rust/core/src/golems.rs`):

- **Players build them** out of two blocks of snow or four of iron, with a carved pumpkin or a jack o'lantern added last. That also works upside down or lying on the ground, and by carving a pumpkin that is already there.
- **Iron golems** fight all monsters except creepers, and throw them up. Zombies, skeletons and spiders fight them too, as long as no player is near. They show cracks, and iron ingots repair them. One that a player has built never hits players.
- **Snow golems** throw snowballs. These don't hurt, but make monsters angry. They leave a trail of snow, unless `mob_griefing` is off, and melt in the rain and in deserts. Shears take the pumpkin off.
- **They are stored like animals.** If there are already 32 animals, the one that is furthest away goes until there is space again, as long as that is more than 32 blocks. Spawn eggs and young animals now get their place in the same way.

Monsters now also fight back when another monster hits them, for example with an arrow.

16 new tests check this. 160 more random games, 12 hours of playing, ended without a mistake, and golems were built in them. On board 1, a simulated player built both, and they fought a zombie, a spider and a creeper. The original client's own code reads everything that was recorded there. With four players, 99% of ticks were late by at most 36 ms. It takes 8 KB of the firmware. Nobody has looked at it with a real client yet.

What is missing: copper golems, and the villages that iron golems protect.

**Horses** (`rust/core/src/horses.rs`):

- **Herds live on the plains**, also in worlds that exist, in places where there were no animals before. All of a herd have the same colour, out of seven, and one of five kinds of markings each. Every horse has its own speed, height of its jumps, and health.
- **Players tame them by riding.** A wild one runs around with the player and throws them off, until it trusts them. Sugar, apples, wheat and other food make that faster. Nobody owns a tame horse: everyone can ride it, as in the original.
- **Saddles and armour** are put on with a click or in the horse's own window, which opens by sneaking or with the key for the inventory while riding. Armour protects it, and both fall down when it dies. Things with a name or enchantments can't be put on, because a horse doesn't remember those.
- **The client of the rider moves a horse with a saddle**, like a boat. It can jump, others see it rear, and everyone hears it gallop. Falls hurt horses only half as much, and the rider only when the horse is hurt. Arrows of riders don't hit their own horse, and riders get off when their head is under water.
- **Golden carrots and golden apples** bring foals, which are like their parents, and sometimes better.
- **They are stored** in the same six numbers as other animals, with age and direction less exact. Tame ones always get a place among the 32 animals.

Before, a grown-up wolf or cat was a young one for 3 seconds after it was loaded, because its age was rounded down.

22 new tests check this. 160 more random games, 12 hours of playing, ended without a mistake, and the random players tamed, saddled and rode horses in them. On board 1, a simulated player tamed two, rode one of them with jumps while another player watched, took its armour off in the window, and got a foal. The original client's own code reads everything that was recorded there. With four players, 99% of ticks were late by at most 33 ms. It takes 15 KB of the firmware. Nobody has looked at it with a real client yet.

What is missing: donkeys, mules and llamas, leads, and the sound of single steps.

**Rabbits** (`rust/core/src/rabbits.rs`):

- **They live in deserts, snowy plains, taigas and on mountains**, two or three together, also in worlds that exist. Their fur fits the landscape: golden in the desert, white or spotted in the snow. Young ones mostly look like one of their parents.
- **They hop instead of walking**, and rest in between: half a second, or hardly at all when they are frightened. Everyone hears it. The height and the pauses are the original's.
- **They run away** from players, wolves and monsters, but come for carrots, golden carrots and dandelions. Players in creative mode don't frighten them. Wild wolves hunt them.
- **They nibble at ripe carrots** in the fields of players, one stage of growth with each bite. `/gamerule mob_griefing false` protects the fields.
- **They leave** meat, hides and sometimes a rabbit's foot, which is needed for potions of leaping.

6 new tests check this. 160 more random games, 12 hours of playing, ended without a mistake, and rabbits hopped, fled, ate and had young ones in them. On board 1, two rabbits came to a simulated player, had a young one, ate its carrots and fled when it changed to survival mode. The original client's own code reads everything that was recorded there. With four players, 99% of ticks were late by at most 37 ms. It takes 2.4 KB of the firmware. Nobody has looked at it with a real client yet.

**Foxes** (`rust/core/src/foxes.rs`):

- **They live in taigas**, in groups of two to four, also in worlds that exist. Those in snowy taigas are white. The third and fourth of a group are young ones.
- **They hunt chickens and rabbits:** they sneak up, crouch, and jump at their prey from up to six blocks away. Sometimes they get stuck in the snow with their head first.
- **They pick sweet berries and glow berries** from bushes and vines, if `/gamerule mob_griefing` allows it.
- **They carry things in their mouth**, which everyone sees. They pick up what lies around, prefer food to other things, eat it after a while, and drop what they carry when they die.
- **They sleep during the day** if there is something above them, sit down now and then, and wake up when someone comes close without sneaking.
- **They run away** from players and wolves. Two of them have a young one after sweet berries or glow berries, and it trusts the player who fed them.

6 new tests check this. 160 more random games, 12 hours of playing, ended without a mistake, and foxes did all of this in them. On board 1, a fox crouched, jumped at a chicken, took what it left and ate it while two simulated players watched, and two foxes had a young one. The original client's own code reads everything that was recorded there. With four players, 99% of ticks were late by at most 36 ms. It takes 6.3 KB of the firmware. Nobody has looked at it with a real client yet.

What is missing: foxes don't hunt fish, look for shelter, screech at night or defend the player they trust, and only 15 kinds of things fit into their mouth.

**Goats** (`rust/core/src/goats.rs`):

- **They live on mountains**, up to three together, also in worlds that exist. One in 50 screams.
- **They jump** up to nine blocks high, but only to places that they can't walk to. The way through the air follows the original's formula. They fall ten blocks farther than others without being hurt.
- **They ram** whoever stands still, players as well as animals and monsters: they take a run-up of four to seven blocks, lower their head, and run. That costs one heart and throws others far away. `/gamerule mob_griefing false` leaves only players in danger.
- **They lose a horn** when they hit logs, stone or ores instead. Players can blow all eight kinds of horns, and everyone within 256 blocks hears it.
- **They give milk**, and have young ones after wheat.

6 new tests check this. 160 more random games, 12 hours of playing, ended without a mistake, and goats did all of this in them. Before that, the random games had found a counter that overflowed while a goat waited for its way. On board 1, goats jumped onto a ledge, rammed a simulated player, gave milk and had young ones, and another player heard the horn. The original client's own code reads everything that was recorded there. It takes 9.5 KB of the firmware. Nobody has looked at it with a real client yet.

What is missing: goats think about 12 places at most before each jump, and they can't ride in boats.

**Polar bears** (`rust/core/src/bears.rs`):

- **They live in snowy plains**, alone or with a young one, also in worlds that exist. They are rare, as in the original.
- **They leave players alone** unless one comes closer than ten blocks while a young one is around, or hurts them. Young ones run away and call the grown-up ones.
- **They warn first:** they stand up and roar before they hit for three hearts.
- **They hunt foxes**, swim fast, and leave cod or salmon.

4 new tests check this. 160 more random games, 12 hours of playing, ended without a mistake. On board 1, a bear stood up, roared and hit a simulated player who came too close to its young one, and it killed a fox. The original client's own code reads everything that was recorded there. With four players, 99% of ticks were late by at most 48 ms. It takes 2 KB of the firmware. Nobody has looked at it with a real client yet.

**Item frames, paintings and armour stands** (`rust/core/src/ornaments.rs`):

- **Frames** hang on walls, floors and ceilings, also glowing ones. They hold any item, with its enchantments, and clicks turn it. The first hit takes the item out, the second one the frame off.
- **Paintings** choose one of the largest pictures that fit, as in the original. Those from the creative inventory show the picture they are for.
- **Armour stands** look at whoever puts them up, and wear what is clicked onto them. An empty hand takes the part that it touches. Two quick hits break them, and they fall if the ground below is gone.
- **All of them stay after a restart.** Arrows and explosions break them, and they drop when nothing holds them any more. No block fits where a stand is.

Up to 64 around all players are shown at the same time, the nearest ones first. Each area of 32×32 blocks has 128 places, one for each of them and one for each piece of armour on a stand. Players are told when there is no space left. Both limits are constants that a larger board can raise.

8 new tests check this, and the random games use all of it now: 160 more of them, 12 hours of playing, ended without a mistake. On board 1, two simulated players hung up frames and a painting, dressed a stand, broke some of it again, and found the rest as they had left it after a restart with another firmware. The original client's own code reads everything that was recorded there. It takes 15 KB of the firmware. Nobody has looked at it with a real client yet.

What is missing: stands don't burn, and they land at once instead of falling visibly.

**Levers, buttons and pressure plates do something** (`rust/core/src/signals.rs`). There are no redstone circuits yet, but their signals reach what is next to them, also through a whole block. Those of redstone torches, blocks of redstone and targets do too.

- **They open and close** doors, trapdoors and fence gates, also those of iron, which no hand can open. They switch redstone lamps and copper bulbs, ring bells, play note blocks, stop hoppers, and light TNT.
- **Pressure plates feel** players, animals and monsters. Those of wood, gold and iron also feel items and arrows.
- **Arrows** press wooden buttons for as long as they are stuck there. They set off targets, and they ring bells.
- **Others hear** when someone opens a door or a gate, and everyone hears levers. Before, they were silent.

14 new tests check this. 112 random games, 8 hours of playing, ended without a mistake. On board 1, two simulated players saw and heard the same, and doors opened 0.03 to 0.06 seconds after a click. The original client's own code reads everything that was recorded there. With four players, 99% of ticks were late by at most 55 ms, and by 48 ms with the version before, which is no more than chance. It takes 5 KB of the firmware. Nobody has looked at it with a real client yet.

One of the tests found an older mistake: items on the ground treated every block like a whole one, so they floated half a block above slabs and a whole one above pressure plates. Now they lie on what is really there.

What is missing: redstone dust, repeaters, pistons, droppers and everything else that makes a circuit, and torches that go out. If the board restarts while a button is pressed, a door stays open until the next signal.

**Bone meal works on nearly all plants** (`rust/core/src/meal.rs`), by the rules of the original:

- **Bamboo grows**, by itself and with bone meal, with its leaves at the top and thicker stems from four blocks on.
- **Huge fungi** of both kinds grow from small ones on their own nylium, with shroomlights and weeping vines.
- **Ground turns green:** moss spreads over stone and carries azaleas, grass and carpets. Nylium grows roots, fungi and sprouts, and spreads over netherrack. On the ground of the sea, seagrass appears, and sea pickles multiply on corals.
- **Plants get larger:** dripleaves, twisting, weeping and glow berry vines, pitcher plants, torchflowers, wildflowers, pink petals, dry grass, bushes, and the hanging seeds of mangroves. Tall flowers drop another one of themselves.

11 new tests check this and the names in messages. 160 more random games, 12 hours of playing, ended without a mistake. On board 1, two simulated players saw the same after each of 11 experiments, among them a huge fungus 15 blocks high, and nothing was left after they had broken it all. The original client's own code reads everything that was recorded there. Nobody has looked at it with a real client yet.

All of this took 14 KB of the firmware. To make up for it, the table of all blocks is packed now: what a block drops, the groups it belongs to and its properties take 30 KB less. A comparison of the old and the new table found the same for all 1,286 blocks. With four players, 99% of ticks were late by at most 47 and 56 ms with the packed table, and by 53 ms without, which is no more than chance.

What is missing: mangroves don't become trees, because of their roots. Bone meal does nothing on glow lichen and carpets of pale moss, and it grows no corals in warm seas.

**High plants grow wild** (`rust/land/src/terrain.rs`), in about as many chunks as in the original:

- **On grass:** tall grass, sunflowers, lilacs, rose bushes, peonies, bushes, and mushrooms here and there. Birch forests have wildflowers on the ground.
- **In the cold forest:** ferns, large ferns and brown mushrooms. There is no snow where they stand, as in the original. Snowy plains have some short grass.
- **Elsewhere:** dry grass in deserts, and tall seagrass in the sea.
- **Existing worlds get them too**, in place of short grass, snow or seagrass. Where someone had already removed the short grass, the upper half of a high plant may float now. A click removes it.

The density is lower than in the original, because there can only be something new where a plant was before. Each chunk only has a few kinds, which keeps it small: 1,068 instead of 1,056 bytes on average around the start.

Two mistakes came to light with this:

- **Some blocks were missing for clients.** A section had space for 16 different blocks, and at borders of landscapes there were sometimes more. Clients then didn't see the last ones, such as leaves. That was the case in 2 of 25,600 chunks, in released versions too. Such sections now use 8 instead of 4 bits for each block, and a test looks at the same 25,600 chunks.
- **The code for chunks had dropped out of the fast memory**, because it had moved to another crate, and the rule for the linker still had the old name. That was only the case on 2027-01-02, and in no release. Now nearly all of this code is there.

| Time per chunk on board 1, with four players who walk | |
|---|---|
| Before, from the flash memory | 4.32 ms |
| With the new plants, from the flash memory | 4.64 to 4.96 ms, depending on where the code happened to lie |
| With the new plants, from the fast memory | 4.48 ms |

160 more random games, 12 hours of playing, ended without a mistake. The original client's own code read all blocks of 1,156 chunks from board 1, and both halves of all 3,065 high plants were there. It takes 5 KB of the firmware. Nobody has looked at it with a real client yet.

**Name tags and leads** (`rust/core/src/leads.rs`):

- **Name tags** with a name from an anvil work on all animals and monsters. Clients turn a "Dinnerbone" upside down and let the colours of "jeb_" change on their own.
- **Leads** work on all animals except fish and squid. An animal on a lead walks to whoever holds it, and it is pulled when it is more than 6 blocks away. Beyond 12 blocks the lead breaks, and it lies on the ground.
- **Fences hold leads:** a click ties all animals that a player leads to it, a click on the knot takes them along again. Shears or a blow untie them.
- **Messages about deaths** tell the name of a monster or an animal, and that of the weapon. If a pet with a name dies, its owner reads how. Falls have their own messages too.
- **Names and knots stay after a restart**, and animals that have one of them always get a place, like pets. Monsters with a name still disappear when nobody is near.

5 new tests check this. 208 more random games, 15 hours of playing, ended without a mistake, and each client had to know the right names and leads in them. Before that, they found one: if a player left and someone else joined within the same tick, animals stayed tied to a player who wasn't there. On board 1, a simulated player led a cow and a wolf around and tied them to a fence, and both were still tied after a restart. The original client's own code reads everything that was recorded there. With four players, 99% of ticks were late by at most 51 ms. It takes 7.5 KB of the firmware. Nobody has looked at it with a real client yet.

Animals now come a few at a time when a player gets close to them, and not a whole region in one tick. That needs less of the stack, so there is more of it left than before, although leads and names need some memory too.

What is missing: leads on boats and squid, and leads from one animal to another.

**Jukeboxes, chiseled bookshelves and decorated pots** (`rust/core/src/holders.rs`):

- **Jukeboxes** play all 22 music discs for everyone within 64 blocks, and show notes. Another click takes the disc out, and so does breaking the jukebox.
- **Creepers leave a disc** if the arrow of a skeleton, stray or parched kills them, one of the 12 that the original has for that.
- **Chiseled bookshelves** hold six books, each in the place that a player clicks at. Enchanted ones keep their enchantments.
- **Decorated pots** take up to a stack of one kind of thing, one with each click. By hand they stay whole. Tools, arrows, snowballs, eggs and tridents break them into bricks.
- **Hoppers fill and empty all three**, and everything in them stays after a restart. Only a song that plays stops then.

6 new tests check this. 240 more random games, 13 hours of playing, ended without a mistake. On board 1, two simulated players heard the same, and found everything again after a restart. The original client's own code reads everything that was recorded there. It takes 4.5 KB of the firmware. Nobody has looked at it with a real client yet.

What is missing: pots can't be crafted with sherds yet, so they all look the same.

**Nearly all trees grow** (`rust/core/src/trees.rs`):

- **Saplings** of acacia, cherry, poplar, dark oak and pale oak become trees now, the last two only from four saplings in a square. Four spruce or jungle saplings become a giant tree, up to 29 or 31 blocks high, and one in ten oaks is a large one with limbs to all sides. Azaleas grow with bone meal.
- **Small mushrooms become huge ones** with bone meal, if there is soil below them. They also spread slowly in the dark.
- **The details are there too:** podzol around giant spruces, vines on giant jungle trees, shelf mushrooms on some poplars, and cherry leaves that hang down.
- **Large trees grow from below within a second, one slice per tick.** The largest have about a thousand blocks, which is too much for one tick. Nothing of a tree is kept in memory but one random number and where it stands, because everything else follows from that and is worked out again for each slice. If the board restarts in that second, the tree stays as it is.

To check the shapes, the original game's own code grew 40,000 trees of each of the 16 kinds on a PC, and so did the server. In 13 kinds, every block is as often in every place, up to chance. In the others, only rare places differ: 1,620 of 19,129 places around giant jungle trees, all of them with vines, 13 of 1,596 in cherry trees and 12 of 1,417 in poplars. Mangroves and bamboo don't grow yet.

On board 1, planting a tree takes at most 24 ms, and two players saw the same blocks. All of it takes 15 KB of the firmware. It would have been 31 KB, but the code that looks through a box of blocks was copied to each place that uses it.

**Monsters overlook players who are invisible**, as in the original: they notice them only from 7% of the usual distance, or from 70% if they wear a full set of armour. Whoever wears the head of a zombie, skeleton or creeper is noticed by those from half as far.

7 new tests check both. 160 more random games, 12 hours of playing, ended without a mistake, and the random players planted all kinds in them. Nobody has looked at it with a real client yet.

**The random players found a mistake that would have disconnected someone.** What a client is told at once has to fit into 4 KB. But 13 advancements and the things in an inventory were longer together, and so was a large chest full of things with names and enchantments. Now the rest follows right after, and the advancements come last. No release has this mistake. 320 more games, 35 hours of playing, ended without any.

**Four random players check the server** (`rust/core/tests/chaos.rs`). They build, dig, fight, trade clicks in windows, use 104 kinds of items, type commands, leave, and follow short plans such as fishing or riding in a boat. Every 10 seconds, each client has to see the same blocks as the server, nothing that isn't there, and every animal or monster next to it. Every 2 minutes, the server restarts, and all blocks have to be there again. The usual tests play four such games of 2.5 minutes. 300 longer ones, 62 hours of playing in total, ended without a mistake. They only found one so far, a number that got too large when copying a full stack in creative mode, which did no harm on the board.

### v0.8.0: faster, experience, effects, weather, fishing, boats, fire, life in the sea, potions and more

Released on 2026-12-31.

**The server got about twice as fast where a lot was built and blown up.** Each stored page can hold changes at any height of its chunk, so looking up one block meant reading up to 40 pages. A profiler showed where the rest of the time went: the second core looks thousands of times per second at what the first one is doing. It is not part of the firmware.

- **The flash chip runs at 80 instead of 40 MHz.** The program is read from there while it runs, so everything gets faster. This was thought to need a new bootloader over USB. But the program can switch by itself at the start (`flash_speed.rs`). It compares 72 KB before and after, four times, and goes back to 40 MHz if a single bit is different. This takes 37 ms.
- **The server remembers at which heights each page has changes** (one bit for every 4 layers, one byte for each page). Most lookups only need a few layers now, and leave out the other pages.
- **The cache keeps the 32 pages that were used last**, and stays right when a page gets another change. Before, a change threw its page out.
- **Packing the pages of a chunk took 45 ms**, nearly all of it for moving data in memory: the chip's own function moves single bytes if the source and the target overlap. Now a plain loop does that.
- **Finding the block that a state belongs to** starts in a table instead of searching through all 1,286 blocks.
- **Some iterators became plain loops.** The compiler is told to save space, so it does not merge them into one loop, and each step costs several function calls.
- **The memory for the new index** comes from work that needs a lot of the stack and can wait: what is in an open chest is stored one tick after the chest is gone.

| Measured on board 1, whose world was much changed | v0.7.1 | now |
|---|---|---|
| Looking up a few layers of a chunk with 35 pages | 1.6 ms | 0.26 ms |
| 27 TNT, three times: 99% of all ticks are late by at most | 49 to 51 ms | 23 ms |
| 27 TNT, three times: the latest tick | 97 to 155 ms | 40 ms |
| Reading a page of the world from flash | 41 µs | 28 µs |
| Free on the stack at the deepest calls | 2.7 KB | 3.2 KB |
| Size of the firmware | 1,083 KB | 1,092 KB |

**Tried with four simulated players on board 1:**

| Check | Result |
|---|---|
| One hour of building, digging, riding, fighting and TNT, with everything up to boats | 14,920 actions, 7,578 blocks compared after joining again, none lost or different. 99% of all ticks are late by at most 14 ms |
| A minute of fire, one in the sea and one with arrows, and two of brewing and potions | the same as on the PC, and no problems. The original's own code reads everything that one player was sent |
| 37 minutes of the same, with everything up to arrows and clouds | 2,149 actions, all confirmed, and nobody lost the connection. 99% of all ticks are late by at most 16 ms. Only 257 blocks were compared, all of them right |
| Repairing tools 200 times in a minute | the right results and prices. The original's own code reads everything that one player was sent |
| An update over Wi-Fi while a player walks and drops 34 diamonds | the player is where the last confirmed step was, and all 64 diamonds are there: in the hand or on the ground |
| Six stacks on the ground during an update | all there, in the same places |
| The published firmware, installed over Wi-Fi with the published installer | world and settings kept, server answers. Brewing, potions and moving on it work as before |
| Sending a chunk of the sea, with plants | 3.5 ms on average, 1.0 KB |

**Not tried:** four data lines for the flash chip instead of two. That needs a permanent setting in the chip, which is different for each manufacturer.

An hour with four players who fly, build, fight, open chests and light TNT, on board 1: 55 visits, 8,897 changes and 205 explosions without a mistake. 99% of ticks were at most 13 ms late, the latest 93 ms.

**Experience and levels** follow the numbers of the original game (`rust/core/src/experience.rs`):

- **Orbs come from** ores that are broken with the right tool, monsters and animals that a player killed, animals that have a young one, furnaces, and players who died. TNT that a player lit gets the points out of ores too.
- **Furnaces remember** what they earned, also after a restart. Whoever takes out the first result gets all of it. If the furnace is broken, the orbs come out of it.
- **Bottles o' enchanting** can be thrown. In creative mode, that is the fastest way to try all of this.
- **Orbs fly to the nearest player** within 8 blocks, first slowly, then faster. They bounce, float, drift in flowing water, and disappear after 5 minutes. A player takes at most one every 2 ticks.
- **Level, progress and points are kept** after leaving and after a restart. Every fifth level makes a sound, which everyone around hears.
- **Dying** costs all of it, and leaves 7 points for each level behind, at most 100. The screen shows the score.
- At most 16 orbs lie around at once (`MAX_ORBS`), and each player hears about them. If there are more, the nearest one is worth more, so that no points get lost.
- **Lava, fire and cactuses destroy orbs and items** now. What is made of netherite survives lava and fire.

Anvils cost levels, see below. Enchanting came in v0.8.1.

| Check | Result |
|---|---|
| Three simulated players on the PC mine, fight, smelt, throw bottles, die and rejoin, twice for a minute | every number as expected |
| Four simulated players on board 1 do the same for a minute | every number as expected, 99% of ticks at most 27 ms late |
| The original's own code reads everything that one of them was sent | no mistakes |
| Free on the stack at the deepest calls | 2.7 KB, as in v0.7.1 |
| Size of the firmware | 1,112 of 1,280 KB: 20 KB more |

**Leaves wither** when their tree is gone (`rust/core/src/leaves.rs`):

- **The rule is the original's:** leaves stay if a log is at most 6 steps away through other leaves. Those that players placed always stay. Withering leaves drop saplings, sticks and apples.
- **Trees of the generated world do it too.** Their leaves don't know how far they are from their log, so the server works it out for everything around a log that disappears: one place per tick, at most 14 blocks to each side.
- **They vanish in bursts.** Leaves get their turn when the server comes past the page they are stored on, on average once in 68 seconds. Two of three leaves of the page go then, one per tick.
- **Each leaf costs two stored changes** in the flash: one because it has no log any more, and one when it is gone.
- **At most 16 places wait** to be looked at (`later.rs`). If there are more, some leaves stay until something changes next to them.

**Effects** work for players (`rust/core/src/effects.rs`):

- **They come from food** (golden apples, rotten flesh, pufferfish, raw chicken, spider eyes, poisonous potatoes, and chorus fruit, which moves players away), and end with milk. Husks, strays and parched cause some too.
- **`/effect give @s <name> <seconds> <level>`** gives any other, and `/effect clear` ends all of them. The client completes the names. `/xp add @s 5 levels` gives experience.
- **27 effects make a difference:** speed, slowness, haste, fatigue, strength, weakness, jump boost, slow falling, levitation, regeneration, poison, wither, instant health and damage, absorption, resistance, fire resistance, water breathing, hunger, saturation, invisibility, glowing, and those that only change what the client shows.
- **At most 6 at once** for each player (`MOST`), and at most 54 minutes each. They are stored with the player.

What is missing: beacons, and the swirls that others see around players with an effect. More health does nothing. If a stronger effect ends, a weaker one from before doesn't come back.

**Husks, strays and parched** appear as often as in the original game: husks and parched in the desert, strays on the snowy plains, all three only under the open sky.

- **Husks** are zombies that don't burn in the sun. Their blows make hungry for 7 seconds.
- **Strays** are skeletons whose arrows make slow for 30 seconds. They burn in the sun.
- **Parched** are skeletons that don't burn. They shoot less often, and their arrows make weak for 30 seconds.

Half of the strays and parched that a player kills drop an arrow of slowness or weakness.

**Creepers can be lit** with flint and steel or a fire charge. They explode 1.5 seconds later, even if everyone runs away.

Since v0.8.1, husks turn into zombies under water.

| Check | Result |
|---|---|
| Felled forests from 8 seeds, compared with a simple calculation that looks at every leaf | the same leaves stay |
| Four players on board 1 fell 223 logs in four forests within seconds | 1,506 leaves should wither, and 87% are gone after 3 minutes. None of the others are. No tick is later than before |
| The same with 64 blocks of TNT instead | the right leaves wither, and again no tick is later |
| Four simulated players on board 1 with effects from commands, food, and all three monsters, for a minute | every effect as expected, also after rejoining. 99% of ticks at most 43 ms late |
| The original's own code reads everything that one of them was sent | no mistakes |
| Free on the stack at the deepest calls | 2.1 KB |
| Size of the firmware | 1,130 of 1,280 KB: 18 KB more |

**Stonecutters and smithing tables** open their windows now.

- **A stonecutter** knows all 351 recipes. The client shows the choices, so it gets a list of them when it joins: 1.6 KB, compressed when the firmware is built.
- **A smithing table** turns diamond tools and armour into netherite, with a template. They stay as worn out as they were.
- **The same list tells the client what fits into furnaces.** Before, it guessed wrong when someone moved things there with the shift key held, and the server had to correct it.

What is missing: armour trims, because items can't remember a pattern yet.

| Check | Result |
|---|---|
| Random clicks in both windows, compared with the original game's code | over 1.4 million. Only netherite armour differs: the original takes it back into the smithing table, for trims |

**It rains now and then** (`rust/core/src/weather.rs`), as often and as long as in the original game: 10 to 20 minutes after 10 minutes to 2.5 hours of dry weather, sometimes with a thunderstorm. `/weather clear`, `rain` or `thunder` changes it, with a time such as `90s` or `2d` if wanted.

- **Clients show all of it by themselves.** They only hear how strong the rain and the thunder are. There is snow where it is cold, and nothing in the desert.
- **Chunks tell the client now how high the world is**, because rain only falls down to there. Before, it would have rained in every cellar.
- **Clouds take some of the daylight.** That is enough for monsters and for sleeping during a thunderstorm. Everyone in bed ends the storm.
- **Rain puts out** players, animals and monsters that burn, and the sun burns nobody in it. It waters farmland and slowly fills cauldrons. A roof keeps it off. As in the original, leaves and glass are a roof, and carpets are not.
- **Lightning** strikes about every 17 seconds somewhere around each group of players, and hurts whoever is there. It prefers those who stand outside. Creepers that it hits explode twice as strongly.
- **It costs no writes to the flash**, except when it changes: what is stored is the time when the next change comes.

What is missing: snow that piles up and water that freezes, because every column would be a stored change. Lightning rods do nothing.

| Check | Result |
|---|---|
| Heights that chunks tell, compared with their blocks | the same in all columns of 144 chunks |
| Four simulated players on board 1 in changing weather, for a minute and a half | all levels of rain and thunder and all lightning as expected. 99% of ticks at most 19 ms late |
| The original's own code reads everything that one of them was sent | no mistakes |
| A chunk on a way through forests | 1,267 instead of 1,036 bytes, and 4.75 instead of 4.45 ms |
| Free on the stack at the deepest calls | 2.0 KB |
| Size of the firmware | 1,143 of 1,280 KB: 7 KB more |

**More plants grow wild:** sugar cane on flat shores, patches of pumpkins on grass, sweet berries in the cold forest, and azure bluets, cornflowers, tulips and lilies of the valley. Before, most of these only came from creative mode.

- **Existing worlds get them too**, because the landscape is worked out each time. Some short grass and some snow turned into something else. Everything that players built stays, and so does the ground.
- **Sugar cane is only one block high there**, and grows once somebody planted it.
- It costs 0.05 ms per chunk, because sugar cane has to know what is beside it.

A test checks 3,600 chunks for plants that don't have what they need. There are none.

What was missing then, high plants and mushrooms, came in v0.8.1, see above.

**Fishing** works (`rust/core/src/fishing.rs`), with the waiting times and chances of the original game:

- **A fish comes after 5 to 30 seconds**, and bites 1 to 4 seconds later: a splash, and the bobber dips. Then there are 1 to 2 seconds to pull. Rain makes it faster, and a roof above the water slower.
- **Out comes** a fish (85%), junk (10%) or treasure (5%), and up to 6 points of experience. Treasure needs open water: 5 by 5 blocks, with nothing above. The luck effect does something now: it brings more treasure and less junk.
- **The hook also pulls** animals, monsters, items and other players.
- **Rods wear out** as in the original: by 1 for each catch, by 5 for a creature, by 3 for an item, and by 2 if the hook was on the ground.

Bows, rods and books from the water are only enchanted since v0.8.1.

| Check | Result |
|---|---|
| 12,000 catches with and without open water and luck | every kind as often as expected |
| Four simulated players on board 1 build pools and fish for a minute and a half | every bite, catch and wear as expected |
| The original's own code reads everything that one of them was sent | no mistakes |
| Free on the stack at the deepest calls | 1.6 KB |
| Size of the firmware | 1,154 of 1,280 KB: 10 KB more |

**`/tp` takes players to others or to places:** `/tp <name>`, `/tp 100 80 -200`, or with `~` for "from here". The client completes names and places. On board 1, the first chunk is there within 0.3 s, also with four players who jump around at the same time.

**Boats and rafts** of all 11 kinds (`rust/core/src/boats.rs`):

- **The client of whoever steers moves the boat**, as in the original game. The server passes on where it is, about 7 times a second. That costs next to nothing.
- **Two players fit in.** The second one steers once the first one is gone. Whoever gets out stands on the shore if there is one in that direction, or else on the boat.
- **Boats without anyone** float, fall and drift with the current here. They don't dive when they fall into the water. If someone steers one under water, everyone has to leave it after 3 seconds.
- **They break** after about 8 punches or one blow with an axe or a good sword, and from explosions. Lava burns them.
- **They stay where they are** after a restart. At most 8 can be in the world (`MAX_BOATS`). If there are more, a message says so.

What is missing: boats with chests, animals and monsters in boats, arrows that hit boats, and boats that push each other.

| Check | Result |
|---|---|
| Four simulated players on board 1 ride in pairs, for a minute and a quarter | 18 rides without a mistake. 99% of ticks at most 17 ms late |
| The original's own code reads everything that one of them was sent | no mistakes |
| Free on the stack at the deepest calls | 1.5 KB |
| Size of the firmware | 1,171 of 1,280 KB: 15 KB more |

**The stack was too small for this at first.** Five of the deepest calls are shorter now: getting hurt in bed, grass that grows, water that washes blocks away, getting out of bed, and lava next to water. The last one could have been too deep already, in rare cases. Now the lava becomes stone in the next tick.

**Fire** burns, spreads and goes out (`rust/core/src/fire.rs`), with the chances of the original game. Until now, flint and steel only lit candles, campfires and TNT.

- **Flint and steel, fire charges, lightning and lava light it.** On soul sand and soul soil it is blue and never goes out.
- **It burns what burns in the original**, as fast as there, and jumps to other things up to 4 blocks above it. Wool, leaves and plants burn best, logs last long. TNT explodes.
- **It goes out** after a while if there is nothing to burn, in the rain, or if someone hits it. On netherrack and magma it stays.
- **At most 24 fires spread at the same time** (`MAX_FIRES`). The others just burn until it is their turn, also after a restart. So a big fire is slower than in the original, but it doesn't hold up the game.
- **It stops spreading when three quarters of the storage are full**, because everything that burns down is a stored change.
- **Existing worlds are safe at first**, because nobody could light a fire in them. But from now on, lava next to wood can start one.

In simulated forests, fires went out by themselves after 2 to 7 minutes and 200 to 530 blocks.

**There is life in the sea:** seagrass on the ground, forests of kelp up to 10 blocks high, and fish and squid (`rust/core/src/swimming.rs`).

- **Existing worlds get the plants too**, like those on land.
- **Cod and squid appear in the sea** 24 to 48 blocks away from players, and vanish further away. At most 8 are there for all players together (`MAX_SWIMMERS`), in the places of animals that aren't used. Nothing about them is stored. Salmon come from spawn eggs, because there are no rivers yet.
- **Fish swim in groups** and flee from players. On land they jump around, and suffocate after 16 seconds.
- **Squid glide** with each stroke of their arms, and leave a cloud of ink when they are hurt. They drop ink sacs.
- **A bucket of water catches a fish**, and pouring it out sets the fish free.

What is missing: other fish, glow squid, dolphins and turtles, and bubbles in the water. Tall seagrass came in v0.8.1. Fish from a bucket vanish like the others when nobody is near.

| Check | Result |
|---|---|
| 3,600 chunks with 62,000 plants under water | all of them stand on ground they can stay on, and end below the surface |
| Half an hour at sea, 30 times away and back | never more than 8, all of them in the water, none left behind |
| Four simulated players dive, hunt squid and catch fish for a minute, on the PC | everyone sees the same fish. Nothing was lost |
| The original's own code reads everything that one of them was sent | no mistakes |
| Free on the stack at the deepest calls | 1.7 KB |
| Size of the firmware | 1,187 of 1,280 KB: 9 KB more |

**Potions work, and brewing stands make them** (`rust/core/src/potions.rs`). All 46 kinds and all recipes come from the original game's data.

- **A brewing stand** takes 20 seconds for up to three bottles, and one blaze powder lasts for 20 times. Everyone sees the bottles in it. It goes on where it was after closing it or after a power cut, like a furnace.
- **Drinking** takes 1.6 seconds and leaves the bottle.
- **Splash potions** work on everyone within 4 blocks, less further away. Healing and harming work the other way round on zombies, skeletons and the like. Before v0.8.1, animals and monsters felt only these two.
- **Lingering potions** leave a cloud for up to 25 seconds (`rust/core/src/clouds.rs`). It becomes smaller all the time, and more each time that it works on someone.
- **Tipped arrows** give an eighth of the time of their potion. Eight of them come out of the crafting grid, with a lingering potion in the middle. Spectral arrows let players glow.
- **Bottles** take water from lakes and cauldrons and pour it back. A splash of water puts out fires, campfires and burning players. Water on dirt makes mud.
- **It costs almost no memory:** what is in a bottle is stored in the place that tools use for their wear.

**Arrows burn** if they fly through fire or lava. Then they set fire to whoever they hit, and light TNT, campfires and candles. Water and rain put them out.

What is missing: animals and monsters don't glow. Wind charging, weaving, oozing and infestation only show their effect. There are no witches before v0.8.1. Blaze powder and nether wart only come from creative mode, because there is no Nether.

| Check | Result |
|---|---|
| Everything that can be brewed out of a bottle of water | 135 bottles: each potion except luck, to drink, to throw and to linger |
| All 46 potions, drunk by a player | each effect has the right strength and duration |
| Four simulated players brew five steps each, and drink and throw 230 potions in between, on the PC | everything came out as it should |
| Four simulated players shoot 96 arrows of all kinds at each other for a minute, and throw 22 lingering potions, on the PC | nothing went wrong |
| The original's own code reads everything that one player was sent in both | no mistakes |
| Free on the stack at the deepest calls | 1.8 KB. Changes are planned in a function of their own now, which also made the firmware 5 KB smaller |
| Size of the firmware | 1,197 of 1,280 KB: 10 KB more |

**Anvils and grindstones repair things**, so levels are good for something now.

- **An anvil** takes what a tool is made of, a quarter of its durability and one level for each piece, or a second one of the same kind for two levels. It gets damaged in 12% of all uses, and breaks after about 25.
- **A grindstone** puts two of the same kind together. It is free, but less is left of them.

Names, repairs that cost more each time, and experience from a grindstone came in v0.8.1.

| Check | Result |
|---|---|
| Four simulated players repair tools 184 times in a minute, on the PC | the right results and prices, and nothing for someone without levels |
| The original's own code reads everything that one of them was sent | no mistakes |
| Free on the stack at the deepest calls | 1.6 KB |
| Size of the firmware | 1,199 of 1,280 KB: 2 KB more |

**Items on the ground survive a restart**, for example during an update over Wi-Fi (`rust/core/src/loose.rs`).

- **They are stored 5 to 13 seconds after they fell.** Most are picked up earlier, and those cost no storage and no wear of the flash chip.
- **Their 5 minutes start again** after a restart.
- **A power cut right after picking something up** can leave it in both places or in none, because players are stored separately, about every 32 seconds.

**An update over Wi-Fi loses nothing any more.** Right before the restart, all players leave and everything is stored: where they are, what they carry, open chests, furnaces, animals, boats and items on the ground. Before, up to 32 seconds could be lost. This works from the update after this one, because the old version does the storing.

| Check | Result |
|---|---|
| Six stacks on the ground, the PC server is killed and started again | all there, in the same places |
| A restart as after an update, in a test: wood in the crafting grid, stone in an open chest, dirt that still falls | all of it is there, and the player is in the right place |
| Free on the stack at the deepest calls | 1.6 KB |
| Size of the firmware | 1,201 of 1,280 KB: 2 KB more |

**Fixed: the PC version sometimes closed a connection for no reason.** Windows can report that reading "is still in progress" when nothing has come yet. Boards don't have this problem.

**Fixed: arrows could hang in the air above a player's head.** If an arrow bounced off a shield or off someone in creative mode, it could stay there until the player moved, and other arrows hurt without a sound or a push meanwhile. v0.7.0 and v0.7.1 have this mistake. Something that flies only hits whoever it comes to from outside now, as in the original.

**Fixed: food on a campfire could change the time of day.** Campfires and the clock were stored in the same place, so after a restart it could be another day, or the food was gone. v0.6.1 to v0.7.1 have this mistake. All of these places are now in one list (`kept` in `rust/core/src/edits.rs`), so that it can't happen again. Food that lies on a campfire during the update is lost.

### v0.7.1: an installer

Released on 2026-12-31. The server itself is the same as in v0.7.0.

`multipotato-setup` (in `rust/installer`) sets up a board without a compiler: it downloads a published version, writes it over USB, asks for the Wi-Fi details, and checks that the server answers. It also changes the network, updates over Wi-Fi and erases the world.

- **The settings moved out of the firmware**, into the `nvs` partition, which was never used. They are a short text, see `rust/core/src/settings.rs`. Published firmware contains no secrets, and updates don't touch the settings.
- **Firmware built with an `sdkconfig` still contains its own settings** and uses those. It also stores them, so that a published version can follow.
- **`slot` in the status tells which program slot is running.** An update that worked always changes it, so the installer and `wifi-bench` notice when the bootloader went back to the version before.
- **Files are named after the Minecraft version**, such as `multipotato-v0.8.0-mc26.3.bin`. The installer asks for the Minecraft version if there are several.
- **Boards with v0.7.0 or older have no stored settings.** Their next update has to be built with `sdkconfig` and their own update key. A published version would not find the network, and without the new bootloader it would take USB to get the board back. All our boards have done this step.
- **Most ports serve one connection at a time.** Asking for the status twice in a row was refused in 21 of 40 tries, which stopped updates over Wi-Fi. The installer and `wifi-bench` now try again for up to 2 seconds.
- **GitHub builds everything** (`.github/workflows/build.yml`). A tag `v*` adds the files to its release. Pushing to `milestone-*` or `mc-*` replaces the files of the pre-release `dev`, one for each Minecraft version. The licences of all libraries come along. Code for 26.4.1 on a branch `mc-26.4.1` would be offered next to 26.3.

| Tried on a board | Result |
|---|---|
| A board without our partition table | set up, world storage erased, server answers |
| Wrong Wi-Fi password, then the right one | explained after about 20 seconds, then connected within 10 |
| Update over Wi-Fi: good, crashing, with another key | kept; went back and reported; refused |
| The published installer on Linux, with the version it downloads from `dev`, over USB and Wi-Fi | installed, world and settings kept, server answers |
| The published installer on Windows, on board 3 with v0.4.0 and the old bootloader | installed, and a real client joined |
| Board 1 from v0.7.0 to a build with settings, then to one without, like a published version | started both times, world kept |
| Size of the firmware | 1,084 of 1,280 KB: 5 KB more than v0.7.0 |

The first three were tried from the Linux PC.

### v0.7.0: sleep, bows and TNT

Released on 2026-12-31. Tried with a real client on the board, and tested with simulated players on the PC and on the board.

**Sleep in beds**, with the rules of the original game:

- **The night is over once everyone sleeps** for 5 seconds. Everybody sees above the hotbar how many are in bed, and sees the others lie there.
- **Not every bed will do:** not by day, from too far away, below a block, with monsters around, or if somebody else is in it. The client says why.
- **Players come back to life beside their bed**, also after a restart. If it is gone or walled in, they start where everyone does, and hear about it.
- **Getting up** looks for a safe place around the bed in the same order as the original. Being hurt, leaving, the morning and a broken bed end the sleep too.
- **The new bed of straw** works for one night. It is gone in the morning, and nobody comes back to life beside it.
- **Beds and shelf mushrooms halve the height of a fall.**
- The original marks a bed as taken in the world itself. Here, the server only looks at who sleeps where, so nothing has to be stored every night.

**Bows and thrown things:**

- **Bows** take a second to draw fully. Then the arrow is fastest, hurts more and leaves a trail of stars. Each shot takes an arrow and wears the bow out. Whoever runs shoots further, and an arrow that goes straight up can hit whoever shot it.
- **Arrows that are stuck can be picked up**, but not those of skeletons, and those of players in creative mode only in creative mode.
- **Snowballs** hurt nobody, but push animals and monsters and make them angry.
- **Eggs** break, and a chick comes out of about one in eight. Brown and blue eggs have chicks for warm and cold places.
- **Ender pearls** take their thrower along, which costs 5 health. The next one has to wait for a second.
- At most 16 arrows and thrown things are in the world at once (`MAX_SHOTS`). Then the oldest ones disappear, first those that are stuck.

Crossbows, tipped and spectral arrows were still missing. They came in v0.8.1, and so did arrows that ring bells and press buttons.

**TNT:**

- **Flint and steel or a fire charge light it.** So do redstone torches, blocks of redstone, levers and buttons next to it, also through a whole block. That was the first thing a signal did here. Pressure plates do it too since v0.8.1, but redstone dust still does nothing.
- **It hops, falls, and explodes after 4 seconds**, also in the water, where it hurts but breaks nothing. All broken blocks leave their items behind, unlike with creepers.
- **Explosions light more TNT**, throw what burns or flies, and destroy items that lie around. Creepers do that now too.
- Whoever lit it is to blame, for players and for monsters.
- At most 12 burn at the same time (`MAX_TNT`), and the rest waits for its turn. There is one explosion at a time, so a cube of 27 takes about 9 seconds. The original is faster.
- What burns is gone after a restart. Burning arrows don't exist yet, so they don't light it.

**Explosions take less time**, because one of TNT breaks far more blocks than one of a creeper:

| Step | Before | Now |
|---|---|---|
| Taking away the broken blocks, for 6 layers | 51 ms | 20 ms |
| of that: waking items and animals around | 16.5 ms | 0.2 ms |
| of that: finding out what the blocks are | 15 ms | 7 ms |
| of that: showing the hole | 9 ms | 1.6 ms |
| The longest tick with 27 TNT | 57 ms | 32 ms |

- **Each stored page is read once** instead of looking up block after block.
- **Blocks that never react are skipped**, such as stone and planks, when things around the hole fall, flow and break.
- **An explosion hurts everyone in one tick and looks at the blocks in the next one**, because both take long.
- Plants and tidying up the world storage wait until it is over.

**Two mistakes of all earlier versions are fixed:**

- **The time of day could be wrong after a restart**, once a world was played for more than 36 minutes. The storage can't hold numbers that large, and the time was stored as if it could.
- **Nobody suffocates in glass any more**, but in pumpkins, melons, farmland and dirt paths.

| Check | Result |
|---|---|
| Two simulated players who sleep for three nights on the board, die and come back | in bed 19 ms after the click at most, no problems |
| Everything they received, read by the original game's code | no errors |
| Two simulated players who shoot at each other and throw everything for 40 seconds on the board | 99% of ticks at most 11 ms late, the latest 21 ms, and the original game's code reads all packets |
| A cube of 27 TNT with two simulated players on the board, three times | all explode, 99% of ticks at most 40 ms late, and the original game's code reads all packets |
| The same with the installer's version, in a nearly empty world | no tick more than 34 ms late |
| The same where a lot was blown up and rebuilt before, three times | 99% of ticks at most 51 ms late, the latest 155 ms. Looking up blocks takes longer there. v0.8.0 improves that |
| A cube of 64 TNT | all explode, in 21 seconds |
| Size of the firmware | 1,079 of 1,280 KB: 11 KB more for beds, 7 for bows, 9 for TNT |
| Deepest calls on the first core | need 14.8 of the 17.6 KB of stack |

**The compiler copies fewer functions into their callers** (`-inline-threshold=25` instead of 225, in `rust/firmware/.cargo/config.toml`), and crash messages contain no file names and lines anymore. The firmware shrank by 175 KB and is about as fast as before. Every setting was measured twice on the board, in the same empty world: two players who build at random, four players at night with 16 more monsters, and two players who fly.

| Compiler setting | Size of 1,280 KB | Working out a chunk | Handling what a player does while building | Stack that is never used |
|---|---|---|---|---|
| `opt-level = 2`, as in v0.6.1 | 1,227 KB | 4.0 ms | 2.5 ms | 2.0 KB |
| World generation with 2, the rest with `"s"` | 1,085 KB | 4.1 ms | 2.5 ms | 1.6 KB |
| `opt-level = "s"` | 1,036 KB | 4.5 ms | 2.6 ms | 1.5 KB |
| **`opt-level = 2` with less copying** | 1,052 KB | 4.1 ms | 2.6 ms | 3.7 KB |

- **Ticks were not later with any of them.** The differences between two runs with the same setting were as large, because the monsters never do the same.
- **A crash can still be traced.** The message lists addresses, and `xtensa-esp32-elf-addr2line -f -C -i -e target/xtensa-esp32-none-elf/release/server <addresses>` finds the lines, with the program from the same build. Tried with a crash on purpose, which led to the right line.
- **The deepest calls of v0.6.1 need 14.6 KB of stack**, not 13.7 as written below. The script that adds them up missed some, because of functions that call each other in a circle. 16.6 KB are there, so it was never close.
- **Another 256 KB for each program slot are possible**, if the world gets 0.9 instead of 1.4 MB. A copy of a real world was moved to the smaller space on the PC, and nothing was lost. This is not needed now. It takes a new partition table, so BOOT would have to be held once.

### v0.6.1: clicks that do something

Released on 2026-12-31. Tried with a real client on the board, and tested with simulated players on the PC and on the board.

- **Eat cake**, one bite at a time. A candle can go on a cake, and it drops when someone eats that.
- **Light candles and campfires** with flint and steel or a fire charge. A click with the empty hand puts candles out, a shovel puts out a campfire, and water both.
- **Cook on campfires:** four things at once, 30 seconds each. The food goes on after a restart. `MAX_CAMPFIRES` limits how many can have food at the same time, 16 here.
- **Write on signs**, on both sides, also on hanging ones. Dye, ink and glow ink change the text, and honeycomb protects it. Each side holds 178 bytes, which is more than the client lets anyone write in normal letters.
- **Press buttons, ring bells, tune and play note blocks.** Buttons come out again after a moment. They only open doors since v0.8.1. The instrument of a note block depends on what is below, or on a head on top.
- **Turn plants into bone meal** in a composter, with the original chances of 122 items.
- **Fill and empty cauldrons** with water, lava and powder snow, and put water into stairs, slabs, fences and the like with a bucket, and out again.
- **Honeycomb protects copper**, and axes scrape it off again, then the green.
- **Put plants into flower pots, carve pumpkins with shears, put lily pads on water, and pick glow berries.**
- **Others hear and see it**, also what tools do to blocks.
- **Long chains of blocks fall completely.** Before, at most 32 blocks could change at once, and the rest of a taller cactus stayed in the air.
- **Scaffolding collapses completely,** with everything on it, and leaves all of its items behind.
- **Any amount of sand can fall.** In v0.6.0, once 24 blocks were about to fall at the same moment, each waited for the others, and nothing fell anymore until the next restart.

Fire itself was still missing: flint and steel only lit what is made for it.

**Placing blocks** is now almost the same as in the original game. Its own code placed all 1,141 items that are blocks, in 1,800 ways each: 2,022,400 of 2.05 million placements are the same, 27,804 more than in v0.6.0. A second comparison puts random blocks around the place and also looks at what happens to these. There, 135,746 of 135,887 placements are the same, apart from the random age of some plants. For that, the exact shape of the sides of all blocks is in a table of 2.5 KB. Scaffolding, chorus plants, kelp, bamboo, redstone dust, note blocks, heads, hanging signs and more have the original rules now.

**The compiler setting is `opt-level = 2`** instead of 3. The code from before this version, with four players who fight 16 monsters on the board:

| Compiler setting | Size of 1,280 KB | Working out a chunk | 99% of ticks late at most | Deepest calls |
|---|---|---|---|---|
| `opt-level = 3`, as in v0.6.0 | 1,244 KB | 3.6 ms | 48 ms | 15.8 KB |
| **`opt-level = 2`** | 1,149 KB | 3.7 ms | 50 ms | 12.8 KB |
| `opt-level = "s"` | 980 KB | 4.2 ms | 56 ms | 15.7 KB |

| Check | Result |
|---|---|
| Four players at night on the board, with up to 9 monsters around each | 99% of ticks at most 22 ms late, the latest 68 ms |
| Two players who build at random, 1,000 actions on the board | half of them confirmed within 23 ms, 99% within 75 ms, all within 182 ms, and both see the same |
| Scaffolding with 517 pieces collapses on the board | gone after 0.2 s, one tick up to 183 ms late |
| A simulated player who uses everything new on the board | half of the 127 actions confirmed within 16 ms, all within 77 ms |
| Signs and campfires, read by the original game's code | 22 packets, no errors |
| A world from v0.6.0 | unchanged, apart from grass that grew |
| Deepest calls on the first core | need 14.6 of the 16.6 KB of stack (corrected later) |
| Size of the firmware | 1,227 of the 1,280 KB it can have: 95 less through the setting, 78 more for what is new |

- **Scaffolding is worked out in one go.** In the original game, every piece counts up its distance step by step when the support is gone, until it is too far away. Here, that read the same pages of the flash up to 10,900 times in one tick, and everyone had to wait for almost a second. But a change never matters more than 6 steps to the side. So the server looks up a box around it once, works out all distances from below to above, and stores the result together. That takes about 300 reads instead of 94,000 for 518 pieces.
- **Looking up a block remembers its neighbours.** The search for one block goes through the changes in its chunk, the newest first, and stops when it finds it. It passes many neighbours on the way, which are often needed next. A cache of 1.1 KB keeps them now. In a comparison with the same actions of four players, 99% of actions need at most 14 instead of 23 ms for reading. A first version always read to the end, to know all neighbours at once. Actions got faster, but ticks had to read 45% more.
- **Texts of signs come after the chunk.** The client forgets them whenever it gets the block again, and that happens twice: with the chunk, and when it works out the light once more.
- **Every stored change is looked at when a chunk is sent**, to find signs. Now the server only compares the number with four ranges, instead of asking what block it is. At night, in one run each, 99% of ticks were at most 39 instead of 46 ms late, and the latest 58 instead of 146 ms.
- **A real sign or campfire was not needed to check the data:** the original game's code loaded what the server sent, as its client does, and shows the same texts and food.

### Things without support, after v0.6.0

Released with v0.6.1. It works with a real 26.3 client on the board.

- **Torches, buttons, ladders, signs, banners, levers, lanterns, bells and the like fall off** when the block they hold on to is gone, at walls and ceilings too. Before, only what stood on top of a block broke with it. It doesn't matter whether a player, a creeper, or falling sand took the block away, or a trapdoor opened.
- **Hanging signs, cakes, wall corals, dripstone, lily pads and hanging plants** need something to hold on to now as well.
- **Vines** need a wall, or a vine above. They can cover several sides of a place, and lose only those without a wall.
- **Cocoa beans** can be planted on jungle wood. They did nothing before, because the item has another name than the block.
- **Flower pots can float**, and candles stay in the air when the block below is gone. The original game does the same.
- **Checked with the original game's code** for all 30,000 states of all blocks, with each neighbour taken away. Portals still stay when they shouldn't.
- **Cost:** 3 KB of the firmware, which leaves 36 KB.

### Placing blocks, corrected in v0.6.0

- **Buttons, levers, torches, ladders, pressure plates, rails, doors, signs, lanterns and the like need something firm** at the side they hold on to, as in the original game. Before, a pressure plate could stand on another one, and a button could hang on a button.
- **A click on a button places nothing** any more. The same goes for beds, signs, repeaters, note blocks and other blocks that react to a click in the original game, even though most of them do nothing here yet.
- **Carpets still go on top of carpets**, because the original game allows it.
- **Checked with the original game's code:** for each kind of block that needs support, it told for all 30,000 states of all blocks whether they give it. For what players use most, only rare cases differ, such as scaffolding and extended pistons.

### Monsters

Works with a real 26.3 client on the board. Also tested with simulated players on the PC and on the board. In the first try with the real client, the first blow of a zombie threw the player out of the game, which is fixed (see the end of this section).

- **Zombies, skeletons, creepers and spiders** appear in the dark in groups of up to four: at night on the surface, and at any time in dark places that someone has dug or built. They are at least 24 blocks away from every player then.
- **They hunt players** in survival mode whom they can see, and find a way around walls. Zombies call others for help. Skeletons keep their distance and shoot arrows, which shields stop. Creepers hiss for 1.5 seconds before they explode, and calm down if the player gets away. Spiders climb walls, leap, and are peaceful in the sun.
- **The sun burns** zombies and skeletons, unless they stand in the shade or in water. Skeletons look for shade.
- **Explosions** hurt and push everyone around, break blocks as far as these allow it, and empty chests.
- **They drop** what they do in the original game, the rare things only if a player had to do with it.
- **There are day and night now.** The time is stored, and only goes on while someone plays. `/time set day`, `noon`, `night`, `midnight` or a number changes it.
- **`/difficulty peaceful`** removes all monsters, heals players and keeps them fed. `/difficulty normal` brings them back. Since v0.8.1, there are `easy` and `hard` too.
- **Spawn eggs** work for all four, but not in a peaceful world.

What is missing: most other monsters, weapons and armour for zombies (added in v0.8.1), and fights among monsters. Monsters are not stored, so they are gone after a restart. For where they appear, light goes through walls, because following it would take too long. Only one explosion goes on at a time, and it doesn't destroy items. Arrows of skeletons can't be picked up, and creepers can't be lit before v0.8.0.

Two constants limit how many there are, and a bigger board can raise them: 16 monsters (`MAX_MONSTERS`, at most 12 for one player), and 32 animals (`MAX_ANIMALS`, 40 before). Where herds already fill all 32 places, spawn eggs for animals do nothing.

| Check | Result |
|---|---|
| Four players in one place who fight 16 monsters, with 20 to 30 animals around, on the board | 99% of ticks at most 32 to 50 ms late in three runs, the latest 93 ms |
| The same with creepers that explode beside the players | 99% at most 47 ms late, the latest 109 ms |
| Four players far away from each other at night | 99% at most 28 ms late, the latest 100 ms |
| One player at night | 99% at most 21 ms late |
| A recording with all four, an explosion and arrows, read by the original game's code | no errors |
| Highest use of the 90.6 KB Wi-Fi heap | 72.1 KB |
| Deepest calls on the first core | need 15.8 of the 20.2 KB of stack |
| Size of the firmware | 1,241 of the 1,280 KB it can have, 38 more than before |

- **Everyone looks at the ground, and that was too slow.** Where a lot has been built, finding out about one block meant reading 11 stored pages on average, and up to 35. With 16 monsters that added up to delays of over a second. The ground is now remembered in cubes of 4 × 4 × 4 blocks: all changes in one are read at once, and only once. That took the longest delay from 567 to 58 ms in the same test.
- **An explosion is spread over several ticks.** Damage comes at once. Then the server looks up 2,197 blocks, sends out the rays, and removes the blocks in layers.
- **Looking for players is rationed.** Monsters look at players nearby every 4 ticks, and at others every 12. After looking for a way, they wait for at least half a second.
- **The memory for finished chunks moved** to where the bootloader was, which left 8 KB more for the monsters and for the stack.
- **A packet can be readable and still be wrong.** The server showed blows of zombies and spiders with a packet that 26.3 only accepts for players, because its numbers have a new meaning there. The client then leaves with a protocol error. Critical hits had an old number too, so nobody saw them. The check with the original game's code only read the packets. It now also applies what the client demands of these, and finds the mistake in the old version.
- **The firmware is almost as large as it can be.** A table for checksums took 16 KB and is now 64 bytes long. With the settings so far, 39 KB remain. Other compiler settings make more room, see above.

### Fighting

What one player can try alone works with a real 26.3 client on the board. The rest is only tested with simulated players on the PC and on the board. The original game's code understands everything that the server sends during a fight.

- **Players can hurt each other** in survival mode. Damage, the time since the last blow, critical hits, and how far a blow throws someone are as in the original game. Swords also hit those beside the target.
- **Armour protects** as well as it should, wears out, and breaks. Netherite makes players harder to move, and fire doesn't harm it. The client shows how full the bar is, and others see and hear what someone puts on.
- **Shields** block everything that comes from the front, a quarter of a second after they are raised. Axes knock them down for five seconds.
- **After being hurt**, only something worse can hurt a player again for half a second. That now holds for falls, fire and everything else too.
- **Deaths** are told in the client's own words and language, with the name of whoever had to do with it. Nobody can be hurt while their client still loads the world.
- **Falling anvils** hurt animals too.
- **The bar for the next blow** is right now. Clients don't work out how fast a weapon is, or how much armour there is, so the server has to tell them.

What is missing: the special blow of the mace, and totems. Spears and enchantments came in v0.8.1.

| Check | Result |
|---|---|
| Four players who fight without a pause, on the board | 99% of ticks at most 34 ms late, the latest 61 to 157 ms while all four join at once |
| Two who fight and two among 40 animals, right after a restart | 99% at most 41 ms late, the latest 85 ms. The same test with the version before: 37 and 65 ms |
| A recording of a fight, read by the original game's code | no errors |
| Deepest calls on the first core | need 15.8 of the 17.7 KB of stack |
| Size of the firmware | 1,203 of the 1,280 KB it can have, 14 more than before |

- **Players and animals share the same path** (`rust/core/src/fighting.rs`), so monsters can use it too.
- **One call cost 20 KB of program.** `clamp` with limits that aren't fixed can panic with a message about them, which needs all the code for printing fractions. `max` and `min` do the same without it.

### Animals

Works with a real 26.3 client on the board. Also tested with simulated players on the PC and on the board. The original game's code understands everything that the server sends about animals.

- **Cows, pigs, sheep and chickens** live in herds of up to four on grass. They wander around, look at players, swim, jump up one block, and stay behind fences.
- **They can be hit.** Weapons, the time since the last blow, critical hits and running count as in the original game. The animals are thrown back, flee, and drop meat, leather, wool or feathers, cooked if they burn.
- **They follow players who hold their food.** Two that were fed have a young one, which follows its parents and grows up after 20 minutes, or sooner with food.
- **Sheep** can be shorn and dyed, and eat grass to grow new wool. **Cows** give milk, and **chickens** lay eggs. Large animals trample fields.
- **Spawn eggs** work, on the ground and on a grown animal of the same kind.
- **Cold and warm places** have their own kinds of cows, pigs and chickens, and sheep in other colours.

What is missing: other animals, leads, name tags, and saddles (horses and saddles came in v0.8.1). There are at most 32 animals around all players together (40 when the tests below were made).

| Check | Result |
|---|---|
| Speed of a walking cow | 0.0863 blocks per tick, the same as the original game's formula gives |
| 40 animals on the board | on average 5.5 ms of the 50 ms per tick, at most 11.6 ms |
| Two players with 40 animals, on the board | 99% of ticks at most 30 ms late, the latest 79 ms |
| The same while two more players mine, and pour out water and lava | 99% at most 20 ms late, the latest 75 ms |
| Four players who fly and build where animals live, on the board | 99% at most 25 ms late, the latest 43 ms |
| What two players see of the same animals | exactly the same positions |
| Deepest calls on the first core | need 15.8 of the 18.2 KB of stack |
| Size of the firmware | 1,189 of the 1,280 KB it can have |

- **Herds follow from the seed** (`rust/core/src/herds.rs`), just like the landscape. So animals that nobody has touched need no storage: they are back at their place when someone returns. Only those that players had something to do with are stored, with 12 bytes each, for regions of 2 × 2 chunks. An animal that moves to another region is written there before it is removed from the old one, so a power cut can't lose it.
- **The ground is remembered in one byte per block** (`rust/core/src/walking.rs`): how high one stands on it, and whether it is water, lava, grass, or something that hurts. Animals look at the same few blocks all the time, and the storage would be far too slow for that.
- **One animal at a time looks for a way**, spread over several ticks, with at most 255 places like in the original game. Animals that stand still cost almost nothing.
- **Numbers with 32 bits instead of 64.** The board has hardware for the short ones only, so positions are split into a block and a place inside of it.
- **The stack was too small in rare cases, also in v0.5.0.** A script now adds up the deepest chain of calls in the finished firmware. In v0.5.0, one needs 23.7 KB of the 17.5 KB there are: if the storage has hardly any free pages left when a player uses bone meal and that breaks an open chest, the server packs the storage right there. That never happened in a test, but it could crash the board. Now only a task in the background does that work, and no chain needs more than 16 KB.
- **The updater borrows its memory** from the Wi-Fi heap while an update runs. That left 14 KB for the animals.

### Milestone 6: flowing water and lava

Works with a real 26.3 client on the board. Also tested with the original game's code on the PC, and with simulated players on the PC and on the board.

- **Water and lava flow** like in the original game: as far, as fast, to the nearest way down, and away again when the source is gone. Two sources of water make a third one, also in fences, slabs and stairs.
- **Lava and water** turn into obsidian, cobblestone and stone, and concrete powder hardens. Plants, torches and the like are washed away and drop their items.
- **Items drift** with the current and float.

What is missing: basalt and bubble columns. When a lot flows at once, it gets slower instead of holding up the game.

| Check | Result |
|---|---|
| 400 small random worlds with water and lava, compared with the original game's code | with one block at a time in the original order, 2 of 794 end differently, by one block each. The server takes blocks that lie close together first, and then 20 of 794 end differently, by a few blocks |
| Which sides of 35,723 blocks let water through, compared in the same way | only scaffolding is different |
| Items in six currents, compared in the same way | at most 0.7 blocks apart on the way, and 0.4 at the end |
| One or two players who pour out water and lava and take it up again, on the board | water has spread after 1.8 to 2.2 seconds (1.75 in the original game), and lava after 4.5 |
| Four players who do that and build all the time, on the board | water after 1.9 to 2.6 seconds; 99% of ticks at most 48 ms late, the latest 82 ms |
| Four waterfalls from 25 blocks above natural ground, on the board | as fast as on the PC, 99% of ticks at most 14 ms late |
| One step of a puddle, on the board | at most 9 to 12 ms to work it out, and 3 to 7 ms to store and send it |
| One bucket of water on flat ground | 22 writes to the flash memory, and 31 when it dries, 5 pages in all |
| A world from v0.4.2 | works in both directions |
| Stack of the first core, and heap | 2 of 17 KB and 24 of 99 KB never used |
| Size of the firmware | 1,112 of the 1,280 KB it can have |

- **One small area at a time** (`rust/core/src/flowing.rs`): each block that flows looks at many others around it, and looking one up in the storage can take 0.1 ms. So the server notes what matters about 32 × 4 × 32 blocks in one byte each, lets everything flow there that is due, and stores and sends it as one change. When the area moves, it keeps what still lies inside. With 16 × 16 blocks, one puddle needed nine areas for each step.
- **Up to 384 blocks can wait** in 4 bytes each. If there are more, or after a restart, the server looks through the stored changes near players for water that isn't done.
- **Measuring on the board changed a lot.** The first version needed up to 61 ms for one step of a single puddle, longer than a tick. Water looks for the nearest way down, and that search followed every path on its own. Now it looks at each place once and notes from which sides it can be reached, with the same result in 35,905 searches. The table with all 1,286 kinds of blocks is in the slow flash memory, so air, water and lava no longer need it, and neither does a block of the same kind as the one before.
- **At most about 15 ms per tick** go to flowing. The rest waits for the next tick, and packing the storage waits as well while something flows.
- **Large parts of the game have their own place in memory.** They used to be put together on the stack, which was too small once the area for flowing came in, and a test version didn't start.

### Updates that can't start

An update that crashed right at the start left the board in a loop until someone held BOOT. Now a new version has to reach the network before it counts. If it restarts earlier, the bootloader goes back to the version before. This needs a bootloader that was built with `CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE`; the one that `espflash` brings along doesn't do it. All four boards have it now. It is in the repository as `rust/firmware/bootloader.bin`, so flashing over USB installs it as well.

Crashes used to stop the board until someone unplugged it. Now it restarts at once, and a watchdog restarts it after 20 seconds if the server hangs. What was built is safe either way.

| New version, tried on the board | The version before is back on the network |
|---|---|
| Crashes when it starts | 2 seconds later |
| Hangs when it starts | 22 seconds later |
| Can't connect to the network | after the 2 minutes it gets for that (tried with 15 seconds) |

### Milestone 6: farming

Works with a real 26.3 client on the board. Also tested with simulated players on the PC and on the board.

- **Crops grow**: wheat, carrots, potatoes, beetroot, melons, pumpkins, nether wart, cocoa, sweet berries, sugar cane and cactuses. They need light, and grow at the speed of the original game, depending on the farmland and the plants around them.
- **Farmland** gets wet from water within 4 blocks and dries out without it. Jumping on it tramples it. Grass spreads to dirt, and dies under blocks.
- **Oak, birch, jungle and spruce saplings** become trees. Leaves drop saplings, and short grass drops wheat seeds.
- **Bone meal** works on all of these, and on grass, where it makes grass and flowers grow.
- **Hunger takes players down to half a heart** on normal difficulty, now that there is something to eat.

What is missing: only blocks that somebody placed or changed grow, not the plants of the generated world. Carrots, potatoes and bone meal only come from creative mode so far. Mangroves don't grow (the other trees, mushrooms and bamboo came in v0.8.1). Light from the sky only falls straight down here, and light from torches goes through walls.

| Check | Result |
|---|---|
| Growth speed in 100,000 random fields, compared with the original game's code | none different |
| Which of 35,723 blocks make the grass below them die, compared in the same way | 14 different, all of them pistons that are pushed out, which don't exist here yet |
| 80,000 trees, half of them with random blocks in the way, compared in the same way | grow in the same places, with leaves as often in each spot, up to chance |
| Four farmers who plant, harvest, trample and grow trees, on the board | 2,660 actions, confirmed after 45 ms in the middle, 99% within 80 ms |
| Growing in a chunk filled with 1,280 blocks of dirt, on the board | at most 11 ms per tick |
| One round through the whole world, with two farmers and two players who fly | 1,365 ticks, as planned |
| A world from v0.4.2 | works in both directions |
| Stack of the first core, and heap | 6 of 19 KB and 23 of 100 KB never used |
| Size of the firmware | 1,065 of the 1,280 KB it can have |

- **The server doesn't pick random blocks** (`rust/core/src/growing.rs`). The original game picks three in each cube of 16 blocks in every tick, thousands of times per tick for four players. Here, only changed blocks can grow, and those are exactly what the storage holds. So the server goes through the storage from start to end, once every 1,365 ticks: the time the original game needs on average until it picks the same block again. Most of these blocks are stone or planks and cost almost nothing.
- **Whole pages at once**: whether a change still counts, and what is above and below it, takes one look through its chunk for all 58 changes on a page. One after the other, a chunk with 1,280 changes took up to 25 ms per tick.
- **A limit per tick, and catching up later**: growing gets about 3 ms per tick, and took at most 7 ms with four players. Changed chunks often lie close together in the flash memory, and the empty part after them makes up for the time.
- **Sugar cane and cactuses count to 2 instead of 16** before they grow, with a chance that gives the same speed. Each step is a write to the flash memory, so this spares it.
- **A tree is stored and sent as one change**, not block by block.

### Milestone 6: chests, barrels and furnaces

Works with a real 26.3 client on the board. Also tested with simulated players on the PC and on the board.

- **Chests, double chests, barrels and ender chests** keep what is in them. Several players can use the same one at once. Lids move and make their sounds, and whatever is inside falls out when the block is broken.
- **Furnaces, blast furnaces and smokers** know all 163 recipes, all fuels, and the original times. They go on where they were after a restart or a power cut, but lose what happened in the last 48 seconds at most, never items.
- At most 24 furnaces (22 since v0.8.0, together with brewing stands) can burn or be open at once, and they stand still while nobody is within 10 chunks. Shulker boxes and dispensers don't open yet. Brewing stands do since v0.8.0, and hoppers since v0.8.1.

| Check | Result |
|---|---|
| Random clicks in the windows of chests and furnaces, compared with the original game's code | over 1.09 million, none different |
| 800 furnaces with random contents for 3,000 steps each, compared in the same way | none different |
| Four players who share a double chest and use furnaces, on the board | 1,187 to 1,679 clicks per run, nothing lost or doubled |
| Time until a chest opens, on the board | 16 ms in the middle, 99% within 63 ms |
| Power cut while a furnace burns | went on 20 seconds further back and finished; the barrel next to it was unchanged |
| A world from v0.4.2 | works in both directions |
| Stack of the first core, and heap | 6 of 20 KB and 29 of 100 KB never used |

- **Contents are stored like building changes** (`rust/core/src/containers.rs`). The storage only knows chunks, positions and numbers, so everything that isn't a block goes into chunks far outside the world: players, ender chests, and one chunk for each container. This needs no second storage and is just as safe when the power goes out. Only open containers and burning furnaces need RAM.
- **A player and the chest they have open are stored right after each other**, when it closes and about every 32 seconds. That leaves a power cut only a few milliseconds in which it could double or lose something. A full chest took 30 ms to store when each stack was written alone. Now all changes on a page are written at once, and the longest action takes 11 ms.
- **The server handles what players do in smaller pieces.** Up to 25 ms could pass in one go, and the Wi-Fi driver only holds 12 received packets. When 30 arrived at the same moment, some were lost and came again 0.3 seconds later. Now it is at most 11 ms. Simulated players who send that many at once still lose some. A real client spreads them out.
- **The heap for Wi-Fi shrank from 108 to 100 KB** to make space for this. That is the calculated worst case from milestone 1; the highest use so far was 73 KB. The firmware takes 990 of the 1,280 KB it can have.

### Milestone 6: survival mode, first part

Every player has a game mode of their own. New players and existing worlds start in creative mode as before, and `/gamemode survival` and `/gamemode creative` switch.

- **Mining** takes the original times, for all blocks and tools, also under water and in the air. Tools wear out and break. Blocks drop what they should, and only for the right tool where that matters.
- **Items lie on the ground**, fall, float, join up and get picked up. There can be 64 at once, then the oldest disappear. They last 5 minutes. Up to v0.7.1, they are gone after a restart.
- **All clicks in the inventory work**, and crafting with 1,217 recipes, in the inventory and at a crafting table.
- **Health and hunger**: falling, drowning, lava, fire, cactuses, magma and suffocating hurt. Food fills up, and with enough of it players heal. Whoever dies loses everything there and starts again at the spawn point.
- **Sand, gravel, concrete powder and anvils fall** when nothing is below them. Whoever gets buried suffocates. Anvils hurt, and get damaged themselves the further they fall. What lands on a slab or torch becomes an item, and concrete powder gets hard in water.
- **Hoes, shovels and axes change blocks**: they make farmland and paths, strip logs and scrape copper.
- **Placing uses things up.** Buckets can be filled and emptied, and right-clicking puts armour on. Armour protects since the step about fighting.
- **`/kill`** helps whoever is stuck.

What is missing: recipes whose result has special properties, such as fireworks, dyed armour and copied maps, don't work, and bundles stay empty.

| Check | Result |
|---|---|
| Random clicks, compared with the original game's own inventory code | 457,237, one different: copying a map, which this server doesn't know |
| Filled crafting grids, compared in the same way | 34,904; the ones that differ are only recipes that are left out on purpose |
| Packets of a session in survival mode, read by the original game's code | all of them, also with falling blocks |
| Four players who mine, build, craft, fall, die and come back, on the board | no mistakes, 99% of ticks at most 5 to 9 ms late in three runs, the latest 21 ms |
| One step of the game (every 50 ms) with these four players | 1.3 ms on average, 6 ms at most |
| Four players who build towers of 14 blocks of sand and dig away the block below | all come down completely, after 1.2 to 1.8 seconds; 99% of ticks at most 43 ms late, the latest 96 ms, because all four build as fast as they can |
| Stack of the first core, and heap | 5 of 15 KB and 36 of 108 KB never used |

- **Mining, drops and recipes come from the original data** (`rust/codegen/src/survival.rs`), as tables of numbers in flash: 66 KB more. The code grew by 90 KB, so the firmware takes 955 of the 1,280 KB it can have. Hardness, crafting leftovers and heights are in none of the reports, so a small Java program asks the server's classes for them (`rust/codegen/Facts.java`).
- **The client guesses the result of every click**, and the server only sends what the client got wrong (`rust/core/src/inventory.rs`).
- **Falling blocks need two messages.** The client gets one when a block starts to fall and one when it lands, and moves it in the same steps as the server in between (`rust/core/src/falling.rs`).
- **The last 64 blocks that were looked at stay in RAM** (`Recent` in `rust/core/src/game.rs`). One action looks at the same few blocks again and again, and each time searched everything that was ever changed in the chunk. Checking for loose blocks after each change made that worse: a change took 2.0 ms, and now takes 1.3.
- **What touches a player counts, not only what is at the feet.** The first version missed cactuses at a corner or at the height of the head.
- **What players do no longer waits for chunks.** The board only read from a connection when it had nothing left to send, so an action right after joining or coming back to life could take 1.4 seconds. Now it is at most 0.4.

### Fixes in v0.4.2

Tested with simulated players on the PC and on the board, and with a real 26.3 client on the board.

- **Players keep their items**: the hotbar, the selected place in it, the other hand, the rest of the inventory and the armour. They are stored like the position, when a player leaves and about every 32 seconds (`rust/core/src/inventory.rs` and `places.rs`). Worlds work in v0.4.1 and v0.4.2 in both directions.
- **Swapping hands works** (F key). The client leaves this to the server, which ignored it.
- **Items that don't exist are ignored.** The server passed any number from a client on to the other players.
- Only the kind and the number of items are stored. Potions, enchanted books and renamed items come back plain. Dropped items disappear.

### Fixes in v0.4.1

Tested with simulated players on the PC and on the board, and with a real 26.3 client on the board.

- **Players continue where they were**, looking the same way and still flying if they were. The position is stored exactly, in the same power-cut-safe storage as the building changes (`rust/core/src/places.rs`), when they leave and about every 32 seconds. Existing worlds stay valid.
- **Light is correct after rejoining.** Holes stayed dark, stored torches gave no light and roofs cast no shadow. The client puts a new chunk's light aside and applies it over the next frames, which overwrote the light of changes that had arrived right after their chunk. The server now sends the changes again 2 to 4 seconds later, each as glowstone, then stone, then the real block within one packet, so that the client works out the light again. Chunks at the edge of the view wait until their neighbours are there.
- The light was checked by playing recordings of the server through the game's own light engine: 135 of 2,170 places near a small building were wrong before, and none are now.

First measurement on the board: 741 ns to encode, decode and check one VarInt (100,000 rounds, mostly 5-byte values, flash at 40 MHz DIO).

| Task | Command |
|---|---|
| Test the shared code on the PC | `cargo test` in `rust/` |
| Run the server on the PC, then join `localhost` with Minecraft 26.3 | `cargo run --release -p desktop` in `rust/` |
| Build the firmware (`server`, `chunk_bench` and `wifi_bench`) | `cargo build --release` in `rust/firmware/` |
| Install or change the settings of a board | `cargo run --release -p multipotato-setup` in `rust/` |
| Flash and show the log (hold BOOT) | `cargo run --release --bin server` in `rust/firmware/` |
| Flash the chunk speed test and show its results (hold BOOT) | `cargo run --release --bin chunk_bench` in `rust/firmware/` |
| Wi-Fi speed test, about 35 seconds | `cargo run --release -p wifi-bench -- 10.42.42.34 speed` in `rust/` |
| Wi-Fi stability test, 1 hour | `cargo run --release -p wifi-bench -- 10.42.42.34 soak 60` in `rust/` |
| Compare transmit power levels, about 75 seconds | `cargo run --release -p wifi-bench -- 10.42.42.34 power` in `rust/` |
| Update the firmware without BOOT | `cargo run --release -p wifi-bench -- 10.42.42.34 update <image>` in `rust/`, with an image from `espflash save-image` |

The firmware build reads the Wi-Fi details from `sdkconfig` and the key from `rust/update-key.txt`, which Git ignores. Without them, or with `MULTIPOTATO_PUBLIC=1`, the board needs the settings from the installer.

### Milestone 1 results (2026-12-30)

Measured with 84 KB of RAM reserved for the rest of the server.

| Check | Result | Target |
|---|---|---|
| Board sends, 1 stream | 888 kB/s | 500 kB/s |
| Board sends, 4 streams in total | 1,137 kB/s | 500 kB/s |
| Board receives | 328 kB/s | none |
| Response time, median | 3.3 ms | none |
| Peak use of the 117 KB Wi-Fi heap | 87 KB | fits |
| 20 KB of RAM kept spare | untouched | 20 KB |
| 75 minutes of traffic both ways, final settings | 8,331 MB sent and 572 MB received, no errors, disconnects or restarts | 1 hour without a disconnect |

Speed varies a lot. The table's first rows are from short runs, while the 75-minute test sent 1,851 kB/s on average, and between 1,271 and 2,118 kB/s in single minutes.

What made the difference, starting from 54 kB/s with frequent timeouts:

1. **Less transmit power.** From 12 dBm up, speed collapses within seconds and stays low until a restart, with ESP-IDF too. The cause is unknown; it is specific to this board or its surroundings. Between 3 and 7 dBm the speed is the same, so the firmware uses 5 dBm.
2. **A better position.** Moving the board closer to the access point, with a new cable and USB port, raised the speed from about 300 to 400 kB/s.
3. **Network code in instruction RAM** (`rust/firmware/ld/rwtext_hook.x`). In three alternating runs each, this averaged 760 kB/s with 1 stream and 739 with 4, against 413 and 398 from flash. It uses 49 KB of instruction RAM, which could not hold data for the server anyway. Since milestone 5, the busiest parts of the chunk code are there too. In v0.8.1, that is nearly all of it, and about 6 KB are left.

4. **Limits on Wi-Fi buffers** (`rust/firmware/src/wifi.rs`). By default the driver may hold 32 packets each way, and the heap peaked at 115 of 117 KB during the 1-hour run. Three alternating runs each:

   | Send / receive limit | Highest peak | 1 stream | 4 streams |
   |---|---|---|---|
   | 32 / 32 (default) | 99 KB | 865 kB/s | 1,627 kB/s |
   | 24 / 16 | 89 KB | 986 kB/s | 1,320 kB/s |
   | **16 / 12 (used)** | 77 KB | 1,006 kB/s | 1,276 kB/s |

   At 16 / 12 the calculated worst case is about 94 KB, or 100 KB with the buffers from step 5. That leaves about 17 KB of the heap free.

5. **Send buffers reserved for the driver.** The access point renews an encryption key every 10 minutes, and the board has to answer. The game's data was allowed to use all 16 send buffers, so under load none was free for the answer, and then the driver gives up the connection. The last of three drops in long tests came exactly at a renewal, and this most likely caused the others too. The driver now has 4 extra buffers for its own packets, and the 75-minute test passed eight renewals without a drop. If Wi-Fi is lost anyway, the firmware keeps its address, so connections pause for under 2 seconds instead of closing.

The ESP-IDF version of the test was about 20% faster than Rust before step 3 and has not been compared since.

**Not tried:** another Wi-Fi channel (the network uses channel 6), and 80 MHz flash. v0.8.0 has it.

### Milestone 2 results (2026-12-30)

- **Login data is 22 KB in flash**, sent in one piece: all 31 registries by name only, plus all tags. `rust/codegen` makes it from the official server's reports.
- **Joining the board takes about 0.3 seconds** from connecting to the last of 121 chunks, and 0.6 seconds for four players at once. The Wi-Fi heap peaked at 73 KB.
- **A flat chunk is about 700 bytes**, including light. The whole join with 121 chunks is 105 KB, against at least 3.4 MB for 25 chunks with bareiron.
- **The compressor needs no working memory.** It takes long runs as single steps, checksum included, so an empty section costs almost no time.
- **The board never decompresses.** The compression threshold is above the size of every client packet that matters, and longer ones are skipped.
- **The real client needed two things the wiki got wrong or left unclear:** the `decorated_pot_pattern` registry is required, and bit sets are prefixed with their length in bytes.
- **The first keep-alive has to wait.** Sent right after the join data, as in v0.1.0, it can reach the client before the client is able to answer, which ends the connection.

### Milestone 3 results (2026-12-30)

The baseline for later optimisation, measured on a second, identical board while the first one filled the same Wi-Fi channel with a stability test. Joining should be faster on a free channel.

| Check | Result | Target |
|---|---|---|
| Chunk size with light, average of 14,400 | 843 bytes (largest 2.2 KB) | 3 KB |
| Working out and compressing a chunk | 9 ms on average, 17 ms at worst | 10 ms |
| Join with 121 chunks | 1.5 s, of which 1.1 s is working out chunks | 2 s for 81 chunks |
| Four players joining at once | 4.4 to 4.8 s | none |
| Wait for a new chunk, flying at 11 blocks/s | 0.1 s, 0.18 s at worst | none |
| Peak use of the 117 KB Wi-Fi heap | 72 KB | fits |

- **The world is a function of the seed and the position**, with 11 kinds of landscape and trees, and no caves yet. Nothing is stored.
- **Ores are left out of the chunks**, because they would make them several times larger. Since milestone 4, they appear when someone digs next to them.
- **All players share one work area**, and a slow client can't hold up the others.
- **Working out chunks is now the slowest part of joining**, so it comes first in milestone 5. Ideas: move the code to instruction RAM, use the second core, calculate the noise on a coarser grid.

### Milestone 4 results (2026-12-30)

Measured with two simulated players on the second board.

| Check | Result |
|---|---|
| Until a change is stored and confirmed | 9 to 13 ms (median), 100 ms at worst |
| Until the other player sees it | 25 to 27 ms (median), 92 ms at worst |
| Changes per second, two players sending as fast as they can | 122 |
| Space for changes | about 300,000 blocks in 1.4 MB of flash |
| Time to store one change while old space is being reused | 0.4 ms on average, 4 ms at worst |
| Opening a full world after a restart | 0.3 s |
| Resets in the middle of building, on the board | 8 of 8 without a lost confirmed change |
| Unplugging the board after building with a real client | nothing missing |
| Simulated power cuts at any step, on the PC | 3,000 of 3,000 without a lost confirmed change |

- **Each change is 4 bytes, written straight to flash** (`rust/core/src/edits.rs`). RAM only holds 17 KB of links between the pages of each chunk.
- **Space comes back while nothing else happens.** Erasing takes about 40 ms, so the server works in steps of up to 0.11 s, before space runs out. The first version did it all at once, which could have stopped everyone for up to 4 seconds *(est.)*, and it gave up while over 40% of the space was still recoverable.
- **Stored changes follow their chunk as normal block changes**, so the client works out light and shadows itself.
- **Blocks follow their surroundings**: stairs, slabs, doors, beds, torches, fences and more. The rules come from tables made from the official server's reports. Falling blocks, flowing water and redstone are not included.
- **Players are not protected from each other.** Everyone can change everything within reach.

### Milestone 5 results (2026-12-30)

| Check | v0.3.0 | Now | Target |
|---|---|---|---|
| Working out and compressing a chunk, average of 200 | 9.5 ms | 3.7 ms | 10 ms |
| Chunk size with light, average of 40,000 | 841 bytes | 789 bytes | 3 KB |
| Join with 121 chunks (5 chunks far) | 1.5 s | 0.6 s | 2 s for 81 chunks |
| Join with 289 chunks (8 chunks far) | not possible | 1.3 s | none |
| Four players joining at once | 2.4 s for 121 chunks each | 2.9 to 4.5 s for 289 each | none |
| How late ticks are at the 99th percentile, 4 players flying and building | 50 ms (before using the second core) | 2 ms, 7.5 ms at worst | 50 ms |
| Until a change is confirmed, during the same test | 13 ms (median), 209 ms (99%) | 10 ms (median), 167 ms (99%) | none |
| Peak use of the 117 KB Wi-Fi heap | 72 KB | 73 KB | fits |
| Resets in the middle of building, on the board | 8 of 8 without a lost confirmed change | 4 of 4 | none lost |
| 24 hours with four simulated players | not tested | passed, see below | no failure |

**The 24-hour test** ran on board 3 with v0.4.0, until 2026-12-31. Four simulated players flew around, built, left and came back.

| What | Result |
|---|---|
| Restarts, lost Wi-Fi connections, failed joins, damaged packets | none |
| Visits, chunks sent, distance flown | 437, 1.9 million, 1,320 km |
| Built places compared after coming back | 163,230 blocks in 174 checks, no difference |
| Wi-Fi heap in use | 47 KB from the first hour to the last, 78 of 117 KB at the peak |
| How late ticks were | 2 ms (99%), 52 ms at worst |
| Until a change was confirmed | 11 ms (median), 44 ms (99%) in a typical minute |
| Changes that were not confirmed within 1.5 to 3 seconds | 7 of 272,227, in 3 of the 1,440 minutes |

- **The Wi-Fi paused now and then**, for up to 7 seconds. In 38 minutes, a confirmation took longer than a second. The 7 late ones belong to such pauses. The server went on during all of them, since no tick was more than 52 ms late, and the Wi-Fi connection stayed. What caused the pauses is unknown.

**The second 24-hour test** ran on board 3 with v0.7.1, until 2027-01-01. This time, the four players also fought, died, opened barrels and lit TNT.

| What | Result |
|---|---|
| Restarts, lost Wi-Fi connections, failed joins, damaged packets | none |
| Visits, chunks sent, distance flown | 466, 1.5 million, 987 km |
| Changes, explosions | 194,668, 4,252 |
| Built places compared after coming back | 205,089 blocks in 136 checks, 18 different: 6 barrels that were open before, and 12 times grass or dirt, most likely because grass grows and withers meanwhile |
| Wi-Fi heap in use | 48 KB from the first hour to the last, 76 KB at the peak |
| How late ticks were | 49 ms (99%), once 4.8 s |
| Until a change was confirmed | 23 ms (median), 88 ms (99%) in a typical minute |
| Changes that were not confirmed within 3 seconds | 21, in 7 of the 1,440 minutes |

- **The server stood still once, for 4.8 seconds,** after 6.5 hours, in a minute with 28 TNT. The cause is unknown. A simulation on the PC, with the times of the flash chip, went through 300 such explosions six times, and no step needed more than 0.25 s of them. v0.8.0 may still do it.
- **The same simulation shows what v0.8.0 brings:** steps with more than 60 ms of work for the flash chip happen 61 to 145 times there, and 2,091 to 2,610 times in v0.7.1.
- **The Wi-Fi paused as in the first test**, for up to 11 seconds. In 34 minutes, a confirmation took longer than a second.
- **v0.8.0 has not been tested for that long.**

- **Loading code from flash was the real cost.** Flash delivers about 10 MB/s, so large unrolled code takes longer to load than to run. Small loops in instruction RAM won, and most of the speed came from doing less: noise for a whole chunk at once, layers as differences, and the compressor finding repetitions in whole words.
- **The landscape is the same as before**, checked with 40,000 chunks, so existing worlds still fit what was built in them.
- **The second core only works out chunks.** Wi-Fi, connections and the game stay on the first one, so a chunk no longer holds up anyone's actions.
- **Players see 8 chunks far instead of 5**, and up to 4 batches of chunks can be on their way at once, as with the official server.
- **Building stays fast in places that change a lot.** Every block that is looked up reads all stored pages of its chunk, and one action looks at about ten blocks. Outdated pages were only cleaned up when space ran out, so a chunk that kept changing would have become slower and slower: in a simulation, one lookup read over 860 pages, and now at most 34. Chunks are now packed while they grow, and the last 32 pages that were read stay in RAM (8 KB). Two players sending as fast as they can went from 90 to 180 changes per second.
- **The board announces its name**, `multipotato-<last number of its address>.local`. This removes a wait of several seconds before joining by address, because the router then knows the name when Windows asks for it. Joining by that name works too, but Windows takes 1 to 3 seconds to look it up. The name has not been tried with a real client yet.
- **Wi-Fi speed did not suffer:** 1,039 kB/s with 1 stream, 2,078 with 4, and 366 receiving.
- **Stacks have space left.** At most 8 of 19 KB are used on the first core, and 6 of 12 KB on the second.

**Not tried:** 8 players (the stretch goal), which needs smaller network buffers for each of them, and 80 MHz flash. v0.8.0 has it.

## Goal

An unmodified Minecraft Java client joins a server running entirely on the ESP32, and several players walk around and build in a persistent, generated world at 20 ticks per second.

**Where it goes from here** (decided on 2026-12-30): towards a feature-complete server that plays like the original, on an ESP32-S31 with 16 MB of extra RAM and an SD card for storage and backups. The current board stays the small version, with as much of it as fits. For the code this means:

- Features follow the original's rules, instead of simple substitutes that would have to be replaced later.
- Limits such as the number of open chests or falling blocks are constants, which a bigger board can raise.
- `core` stays free of hardware code.
- **Bedrock Edition support, as an optional feature** of the firmware, off by default and inspired by GeyserMC and Floodgate. The server itself speaks the Bedrock protocol and translates it to its own game, and accepts Bedrock logins without a Java account. It needs the S31's extra RAM and UDP buffers, and it shares the player limits with Java players. It comes after the Java server runs on the S31.

**Not goals on the current board:** complete parity, redstone, the Nether or End, Bedrock Edition, online-mode authentication, exposure to the internet.

## Hardware

| | |
|---|---|
| Chip | ESP32-D0WD-V3, two 240 MHz cores, single-precision FPU |
| RAM | 520 KB total, of which 320 KB is data RAM shared with Wi-Fi. WROOM-32 modules have no PSRAM |
| Flash | 4 MB |
| Boards | Four identical ones, `10.42.42.34` (COM5 at the moment), `10.42.42.36` (COM6), `10.42.42.37` (COM7) and `10.42.42.38` (at the Linux PC), so that long tests don't block everything else |
| Connection | Updates over Wi-Fi. Flashing over USB serial (CH340) needs BOOT held, except for `10.42.42.38` at the Linux PC. Whether the board or the PC makes the difference is unknown |

RAM is the tightest limit, then network output. Raw CPU comes third.

## What already exists

| Project | Stack | Relevance |
|---|---|---|
| [bareiron](https://github.com/p2r3/bareiron) | C, protocol 772, GPL-3.0 | The one to beat. Generates terrain on demand and stores only changes |
| [block-chain](https://github.com/DecDuck/block-chain) | Rust `no_std`, ESP32-C3, AGPL-3.0 | Closest match, but an early prototype with 7 commits, last updated Nov 2025 |
| [Macerun](https://github.com/4ngel2769/macerun) | C, ESP32-S3 with 8 MB PSRAM, protocol 754, GPL-3.0 | Up to 4 players, on much larger hardware |

I found no finished Rust server for the original ESP32. All three are copyleft and this project uses the MIT licence, so don't copy code from them. A comparison on 2026-12-30 found only standard lines in common, such as imports.

### Where bareiron leaves room

From its source code:

- Each chunk is at least **135 KB**, uncompressed: 20 sections at a fixed 8 bits per block, plus 53 KB of light data that is only `0x00` or `0xFF`.
- A join at its default view distance of 2 sends 25 chunks, so at least **3.4 MB**.
- About 266 separate socket writes per chunk *(est.)*.
- Every block lookup scans the whole list of up to 20,000 changes, which takes 120 KB of RAM.
- One thread, one tick per second.

## Decisions

### 1. Bare-metal Rust (`esp-hal`), with ESP-IDF as the fallback

| | `esp-hal` + `esp-radio` + `embassy` | Rust on ESP-IDF |
|---|---|---|
| RAM control | Full | Shared with FreeRTOS and lwIP |
| Wi-Fi speed | Slower by default, tunable | Faster, well documented |
| Maturity | `esp-radio` is 1.0.0-rc.0, many settings unstable | ESP-IDF is mature, Rust bindings are community-run |
| Windows build | Plain Cargo | Known problems with long paths and projects under `C:\Users` |
| ESP-IDF 6.1 on this chip | Not needed | Not explicitly confirmed |

Compression should make Wi-Fi speed much less important, so RAM control wins. In [community tests](https://github.com/esp-rs/esp-hal/issues/6698) on an ESP32-S2, bare-metal upload was 253 kB/s by default and 932 kB/s tuned. **Nobody in that test measured the original ESP32**, so milestone 1 does that before anything depends on it.

All game code goes in a platform-independent crate, so changing platform would only replace the network and storage layer.

### 2. Target Minecraft 26.3 (protocol 777) first

- It is installed on this PC, and its game file confirms protocol 777.
- The [Minecraft Wiki](https://minecraft.wiki/w/Java_Edition_protocol/Packets) documents exactly this version.
- 26.4.1 is reported as [protocol 779](https://github.com/minekube/gate/pull/1459), which the wiki doesn't cover yet.

Packet IDs, block IDs and tags will be generated at build time from the official server's data reports, not typed by hand. That should make 26.4.1 a small later step. The reports need Java 25, which the Minecraft launcher has already installed.

### 3. Creative building first, survival later

Creative mode tests the hard parts (chunks, networking, storage) without inventories, health or mobs. It is still what new players start with.

## Architecture

```
rust/
  core/      no_std: protocol, terrain, chunk encoder, world edits, game tick
  firmware/  ESP32: Wi-Fi, TCP, flash storage, tasks
  desktop/   the same core on Windows, for fast testing with a real client
  codegen/   makes the ID lists, recipes and login data in core from the official server's reports
  mc-data/   the official server and its reports, ignored by Git
  bench/     measurements, with an ESP-IDF version of the test firmware; bot clients later
```

- **Core 0:** Wi-Fi, TCP and the game. **Core 1:** working out chunks.
- No heap use in `core`; every buffer has a fixed size.
- Wi-Fi details live in a file that Git ignores.

### RAM budget *(est.)*

| Use | KB |
|---|---|
| Wi-Fi driver heap (worst case with the limits from milestone 1) | 100 |
| TCP buffers, 4 players at 10 KB | 40 |
| World edits, with the last pages read | 25 |
| Task stacks | 32 |
| Chunk encoder and output buffer | 12 |
| Players and entities | 25 |
| **Total** | **234** |

A minimal Rust build with the Wi-Fi library leaves about 261 KB for all of this (165 KB main RAM plus 96 KB reclaimed from the bootloader), read from the compiled program. Milestone 1 confirmed it on the board: Wi-Fi ran at full speed with 4 players' TCP buffers and 84 KB reserved for the rest, including 20 KB spare.

## Optimisation strategy

Ordered by expected gain. Each step is measured before and after, and dropped if it doesn't help.

1. **Send less per section.** All-air and all-stone sections take a few bytes using single-value palettes. Mixed sections use 4 bits per block instead of 8.
2. **Compress as we generate.** Write zlib output directly from the terrain, emitting long runs as single matches, without first building the 4 KB block array. This also shrinks light data to well under 1 KB.
3. **Never store terrain.** It is a function of seed and position, using integer maths only.
4. **Index world edits by chunk**, so a lookup no longer scans everything.
5. **Skip registry contents.** The client already has vanilla data, so we send names only: about 6 KB *(est.)*, stored ready-made in flash. Tags are extra.
6. **Batch socket writes** into full TCP segments, and pace chunks using the client's own feedback.
7. **Keep hot code in instruction RAM.** Flash is slow on this board: this nearly doubled the Wi-Fi speed. 80 MHz flash (QIO if the board supports it) may help the rest.

### Modelled chunk size

Blocks only, averaged over 25 synthetic terrain chunks. "Ores" replaces 1% of stone at random.

| Encoding | Without ores | With ores |
|---|---|---|
| Fixed 8-bit | 96 KB | 96 KB |
| Adaptive palette | 5.3 KB | 18.9 KB |
| Adaptive + zlib | 0.3 KB | 1.5 KB |

These used desktop zlib. A streaming ESP32 encoder will compress less well, so the target is **3 KB per chunk including light**: about 75 KB for a 25-chunk join, compared with at least 3.4 MB for bareiron.

## Milestones

| # | Version | Build | Done when |
|---|---|---|---|
| 0 | | Rust toolchain, workspace, core tests on the PC | Core tests pass on the PC and a Rust program runs on the ESP32 |
| 1 | | **Wi-Fi benchmark (go/no-go): go** | At least 500 kB/s upload, 220 KB budget fits with 20 KB spare, 1 hour without a disconnect |
| 2 | 0.1 | Server list entry, login, flat platform | A 26.3 client stands in the world for 10 minutes |
| 3 | 0.2 | Generated terrain and chunk streaming | Walking around works, with baseline numbers recorded |
| 4 | 0.3 | Break and place, flash storage, multiplayer, chat | Two players build together and edits survive a power cut |
| 5 | 0.4 | Optimisation passes | Targets below are met |
| 6 | 0.5 | Survival mode: mining, crafting, health, chests, furnaces, farming | A player can live from what the world gives |
| 6 | 0.6 | Survival mode, second part: animals, fighting, and monsters | All three work with a real client, and 99% of ticks are at most 50 ms late |
| 7 | | Deferred, may never be built: several boards share one world, for more players and more edits | |
| 8 | | ESP32-S31: the same server with more RAM and an SD card | See below; to be planned when the board is here |
| Later | | Towards full parity: enchanting, brewing, redstone, other dimensions, 26.4.1 | |

Milestone 1 passed, so ESP-IDF is only needed if `esp-radio` causes trouble later.

Milestones 2 to 4 are built on the desktop version first, then moved to the board.

Releases are numbered `v0.<minor>.<patch>`: a finished milestone raises the minor number, fixes in between raise the patch number. Between releases, the version in the `Cargo.toml` files ends in `-dev`. The server list shows the version, and the address of the board.

### Milestone 8: what is known before the board is here (2026-12-31)

**The server already builds for the ESP32-S31.** `cargo s31` in `rust/firmware` compiles the same source for it, and `espflash` makes an image of 1,142 KB (the current chip's has 1,144 KB). Nobody has run it yet, because the board is not here. The chip is a feature of the firmware: `esp32` (default) or `esp32s31`. Only one thing had to be left out, `flash_speed.rs`, which doubles the flash speed of the old chip.

| | ESP32 | ESP32-S31 |
|---|---|---|
| Processor | two Xtensa cores, 240 MHz | two RISC-V cores, 320 MHz |
| RAM inside the chip | 520 KB in several parts, 320 KB of it for data | 512 KB in one part |
| Free for the main stack, with the same limits | 12 KB | 174 KB |
| Extra RAM | none | 16 MB at 200 MHz (250 MHz is possible) |
| SD card | | `esp-hal` SDMMC driver: 1 or 4 data lines, SDIO device mode, no SPI mode, no UHS-I speeds |

What the libraries offer for it (`esp-hal` 1.3.0, `esp-radio` 1.0.0-rc.0, `esp-rtos` 0.5.0):

- Wi-Fi and the second core have support, but the chip is missing from the table of tested chips in `esp-radio`. Wi-Fi speed and stability are therefore the first thing to measure, as in milestone 1.
- The extra RAM can hold the heap and single variables (`#[ram(unstable(psram))]`). With `ESP_HAL_CONFIG_CODE_IN_PSRAM` the whole program can run from there, which should be faster than from flash.
- The SD card controller has two slots with fixed pins. The first one uses GPIO20 to 25 (data 0 to 3, clock, command), the second one shares pins with Ethernet. The breakout has to match one of them; otherwise the card can only be used over the slower SPI. The driver only moves blocks: a file system is still needed, or the world is stored on the card directly.
- **Planned hardware:** an Adafruit 4682 microSD SPI/SDIO breakout (3.3 V only, no level shifter, no card included), with a 512 GB microSD card. A 512 GB card is SDXC, so it must be formatted as exFAT or FAT32 (`mkfs.vfat -F 32` on Linux), and exFAT is the first thing to check against the file-system crate. The breakout goes on slot 1 (GPIO20 to 25), which leaves slot 2 and Ethernet free. The card's power has to be 3.3 V, and it must not be wired to 5 V or VBAT. The Adafruit schematic and Learn guide still need checking before wiring.
- The `esp-hal` 1.3.0 driver was read in the local cargo registry: it handles SD and MMC cards through the `sdio` crate, including the high-capacity path, and has an optional power-enable pin. Nothing here has run on a board yet.
- There are also drivers for Ethernet and USB. A cable would avoid the limits of Wi-Fi.

The first steps, once it is here: read the chip's version and the sizes of flash and extra RAM, install the server unchanged, measure Wi-Fi and chunks, then raise the limits (players, view distance, animals, items), and only then add the SD card.

Still open: a partition table for more than 4 MB of flash, a bootloader that goes back to the version before, and support in the installer.

## Performance targets

| Metric | Target |
|---|---|
| Chunk size on the wire | 3 KB average or less |
| Chunk generation and encoding | 10 ms or less |
| Join to playable, view distance 4 (81 chunks) | 2 s or less |
| Tick time, 4 players | under 50 ms at the 99th percentile |
| Players at view distance 4 | 4, stretch goal 8 |
| Stability | 24 hours with bots |

## Risks

| Risk | Response |
|---|---|
| Wi-Fi too slow or unstable on this chip | Milestone 1 passed, but the cause of the collapse at high power is unknown: keep it at 5 dBm |
| `esp-radio` is a release candidate | Keep `Cargo.lock` and update the `esp-*` crates as a set. The installed Xtensa compiler (1.100) meets its minimum, and a trial build works |
| Client rejects reduced registries or tags (sources disagree on what is required) | Start with the full set, remove entries one at a time |
| Unclear whether light data can be left out | Test it; compression makes it cheap anyway |
| Flash wear and slow erases | Append-only log that uses all sectors in turn and erases while nothing else happens |
| No login check in offline mode | Keep it on the local network, add a name allowlist |
| The firmware fills 1,236 of its 1,280 KB | Look for large parts before each new step. Bigger ones wait for the ESP32-S31 |

## Sources

- Protocol: [packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets), [chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format), [registries](https://minecraft.wiki/w/Java_Edition_protocol/Registries), [login FAQ](https://minecraft.wiki/w/Java_Edition_protocol/FAQ)
- Rust on ESP32: [esp-hal releases](https://github.com/esp-rs/esp-hal/releases), [esp-radio](https://docs.espressif.com/projects/rust/esp-radio/1.0.0-rc.0/esp32/esp_radio/index.html), [Rust on ESP book](https://docs.espressif.com/projects/rust/book/), [ESP-IDF bindings](https://github.com/esp-rs/esp-idf), [ESP-IDF template](https://github.com/esp-rs/esp-idf-template)
- Hardware: [memory types](https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-guides/memory-types.html), [Wi-Fi performance](https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-guides/wifi-driver/wifi-performance-and-power-save.html), [speed guide](https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-guides/performance/speed.html)
- Rust Wi-Fi speed: [esp-hal #6698](https://github.com/esp-rs/esp-hal/issues/6698), [esp-hal #6790](https://github.com/esp-rs/esp-hal/issues/6790)
