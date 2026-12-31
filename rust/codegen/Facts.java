import java.io.PrintStream;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Proxy;
import java.util.Map;
import java.util.StringJoiner;
import java.util.concurrent.ForkJoinPool;
import net.minecraft.SharedConstants;
import net.minecraft.commands.Commands;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.WorldLoader;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.permissions.PermissionSet;
import net.minecraft.tags.BlockTags;
import net.minecraft.world.item.HoneycombItem;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.level.BlockGetter;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.LevelReader;
import net.minecraft.world.level.WorldDataConfiguration;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.FireBlock;
import net.minecraft.world.level.block.LiquidBlockContainer;
import net.minecraft.world.level.block.SpreadingSnowyBlock;
import net.minecraft.world.level.block.SupportType;
import net.minecraft.world.level.block.WallBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.material.FlowingFluid;
import net.minecraft.world.phys.shapes.BooleanOp;
import net.minecraft.world.phys.shapes.Shapes;
import net.minecraft.world.phys.shapes.VoxelShape;

/** Writes the facts about blocks and items that the official server's reports leave out. */
public class Facts {
    public static void main(String[] args) throws Exception {
        PrintStream out = new PrintStream(args[0], "UTF-8");
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        loadTags();

        StringJoiner hardness = new StringJoiner(",\n"), tools = new StringJoiner(",\n");
        StringJoiner heights = new StringJoiner(",\n"), conductors = new StringJoiner(",\n");
        StringJoiner resistances = new StringJoiner(",\n");
        StringJoiner supports = new StringJoiner(",\n"), shades = new StringJoiner(",\n"), fluids = new StringJoiner(",\n");
        StringJoiner instruments = new StringJoiner(",\n"), burning = new StringJoiner(",\n"), caught = new StringJoiner(",\n"), signals = new StringJoiner(",\n"), roofs = new StringJoiner(",\n");
        for (var block : BuiltInRegistries.BLOCK) {
            var name = BuiltInRegistries.BLOCK.getKey(block);
            var state = block.defaultBlockState();
            instruments.add("\"" + name + "\": \"" + state.instrument().getSerializedName() + "\"");
            var odds = burningOf(block);
            if (!odds.equals("0, 0")) burning.add("\"" + name + "\": [" + odds + "]");
            if (state.ignitedByLava()) caught.add("\"" + name + "\"");
            if (state.isSignalSource()) signals.add("\"" + name + "\"");
            hardness.add("\"" + name + "\": " + block.defaultDestroyTime());
            resistances.add("\"" + name + "\": " + block.getExplosionResistance());
            var shape = block.defaultBlockState().getCollisionShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO);
            heights.add("\"" + name + "\": " + (shape.isEmpty() ? 0 : shape.max(Direction.Axis.Y)));
            if (block.defaultBlockState().isRedstoneConductor(EmptyBlockGetter.INSTANCE, BlockPos.ZERO)) conductors.add("\"" + name + "\"");
            if (block.defaultBlockState().requiresCorrectToolForDrops()) tools.add("\"" + name + "\"");
            fluids.add("\"" + name + "\": [" + openSides(block) + ", " + (block instanceof LiquidBlockContainer) + ", " + isWashedAway(block) + "]");
            if (state.is(BlockTags.BLOCKS_MOTION_IN_HEIGHTMAP) || !state.getFluidState().isEmpty()) roofs.add("\"" + name + "\"");
            if (givesShade(block)) shades.add("\"" + name + "\"");
            if (isPicky(block)) supports.add("\"" + name + "\": [" + supportsOf(block) + "]");
        }
        StringJoiner leftovers = new StringJoiner(",\n");
        for (var item : BuiltInRegistries.ITEM) {
            var left = item.getCraftingRemainder();
            if (left == null) continue;
            var name = BuiltInRegistries.ITEM.getKey(item);
            leftovers.add("\"" + name + "\": \"" + left.item().getRegisteredName() + "\"");
        }
        StringJoiner waxed = new StringJoiner(",\n");
        HoneycombItem.WAXABLES.get().forEach((from, to) ->
            waxed.add("\"" + BuiltInRegistries.BLOCK.getKey(from) + "\": \"" + BuiltInRegistries.BLOCK.getKey(to) + "\""));
        out.println("{\"hardness\": {\n" + hardness + "},\n\"resistances\": {\n" + resistances + "},\n\"heights\": {\n" + heights + "},\n\"needs_tool\": [\n" + tools
            + "],\n\"conductors\": [\n" + conductors + "],\n\"crafting_leftovers\": {\n" + leftovers
            + "},\n\"roofs\": [\n" + roofs + "],\n\"catches\": [\n" + caught + "],\n\"burning\": {\n" + burning + "},\n\"shades\": [\n" + shades + "],\n\"instruments\": {\n" + instruments + "},\n\"signals\": [\n" + signals + "],\n\"waxed\": {\n" + waxed
            + "},\n\"fluids\": {\n" + fluids + "},\n\"supports\": {\n" + supports + "},\n\"lights\": [\n" + lights()
            + "],\n\"potions\": {\n" + potions() + "},\n\"sides\": [" + sides() + "]}");
        out.close();
        System.exit(0);
    }

    /** The colour of each potion and its effects: which, how strong, how long, and whether it is over at once. */
    static String potions() {
        var all = new StringJoiner(",\n");
        for (var potion : BuiltInRegistries.POTION) {
            var effects = new StringJoiner(", ");
            for (var effect : potion.getEffects())
                effects.add("[\"" + BuiltInRegistries.MOB_EFFECT.getKey(effect.getEffect().value()) + "\", " + effect.getAmplifier() + ", " + effect.getDuration() + ", " + effect.getEffect().value().isInstantaneous() + "]");
            var colour = new PotionContents(BuiltInRegistries.POTION.wrapAsHolder(potion)).getColor();
            all.add("\"" + BuiltInRegistries.POTION.getKey(potion) + "\": [" + colour + ", [" + effects + "]]");
        }
        return all.toString();
    }

    /** How easily fire spreads to a block, and how fast it burns down. */
    static String burningOf(Block block) throws Exception {
        var odds = new StringJoiner(", ");
        for (var name : new String[] {"igniteOdds", "burnOdds"}) {
            var field = FireBlock.class.getDeclaredField(name);
            field.setAccessible(true);
            var known = ((Map<?, ?>) field.get(Blocks.FIRE)).get(block);
            odds.add(known == null ? "0" : known.toString());
        }
        return odds.toString();
    }

    /** What a block can stand on depends on tags, which are only there after loading the data. */
    static void loadTags() throws Exception {
        var packs = new WorldLoader.PackConfig(ServerPacksSource.createVanillaTrustedRepository(), WorldDataConfiguration.DEFAULT, false, true);
        var config = new WorldLoader.InitConfig(packs, Commands.CommandSelection.DEDICATED, PermissionSet.NO_PERMISSIONS);
        WorldLoader.load(config, context -> new WorldLoader.DataLoadOutput<>(0, context.datapackDimensions()), (manager, resources, access, data) -> {
            resources.updateComponentsAndStaticRegistryTags();
            return resources;
        }, ForkJoinPool.commonPool(), Runnable::run).get();
    }

    static final BlockPos PLACE = new BlockPos(0, 100, 0);
    static BlockState below, beside;

    /** A world in which only the layer below a place has blocks. */
    static final InvocationHandler WORLD = (world, method, args) -> {
        switch (method.getName()) {
            case "getBlockState": return stateAt((BlockPos) args[0]);
            case "getFluidState": return stateAt((BlockPos) args[0]).getFluidState();
            case "getRawBrightness", "getMaxLocalRawBrightness": return 10; // enough for crops, and not too much for mushrooms
            case "getBlockEntity": return null;
            case "getMinY": return -64;
            case "getHeight": return 384;
            case "isClientSide": return false;
        }
        if (method.isDefault()) return InvocationHandler.invokeDefault(world, method, args);
        throw new UnsupportedOperationException(method.toString());
    };

    static BlockState stateAt(BlockPos at) {
        if (at.getY() != PLACE.getY() - 1) return Blocks.AIR.defaultBlockState();
        return at.equals(PLACE.below()) ? below : beside;
    }

    static final LevelReader world = (LevelReader) Proxy.newProxyInstance(Facts.class.getClassLoader(), new Class<?>[] {LevelReader.class}, WORLD);

    /** Whether grass below a block gets no light. */
    static boolean givesShade(Block block) throws Exception {
        var canStayAlive = SpreadingSnowyBlock.class.getDeclaredMethod("canStayAlive", BlockState.class, LevelReader.class, BlockPos.class);
        canStayAlive.setAccessible(true);
        below = block.defaultBlockState().trySetValue(BlockStateProperties.WATERLOGGED, false);
        beside = Blocks.AIR.defaultBlockState();
        return !(boolean) canStayAlive.invoke(null, Blocks.GRASS_BLOCK.defaultBlockState(), world, PLACE.below(2));
    }

    /** The sides through which water can get into a block and out of it, one bit for each. */
    static int openSides(Block block) throws Exception {
        var canPass = FlowingFluid.class.getDeclaredMethod("canPassThroughWall", Direction.class, BlockGetter.class, BlockPos.class,
            BlockState.class, BlockPos.class, BlockState.class);
        canPass.setAccessible(true);
        int sides = 0;
        for (var side : Direction.values()) {
            var passes = (boolean) canPass.invoke(null, side, EmptyBlockGetter.INSTANCE, PLACE, block.defaultBlockState(), PLACE.relative(side),
                Blocks.AIR.defaultBlockState());
            if (passes) sides |= 1 << side.ordinal();
        }
        return sides;
    }

    static boolean isWashedAway(Block block) {
        return !(block instanceof LiquidBlockContainer) && block.defaultBlockState().is(BlockTags.WASHED_AWAY_BY_FLUIDS);
    }

    static boolean canStay(Block block, Block support) {
        below = support.defaultBlockState();
        beside = (block == Blocks.SUGAR_CANE ? Blocks.WATER : Blocks.AIR).defaultBlockState();
        return block.defaultBlockState().canSurvive(world, PLACE);
    }

    /** Whether a block needs something special below, and not just anything solid. */
    static boolean isPicky(Block block) {
        return !canStay(block, Blocks.AIR) && !canStay(block, Blocks.STONE);
    }

    static StringJoiner supportsOf(Block block) {
        var names = new StringJoiner(", ");
        for (var support : BuiltInRegistries.BLOCK) {
            if (canStay(block, support)) names.add("\"" + BuiltInRegistries.BLOCK.getKey(support) + "\"");
        }
        return names;
    }

    /** What each state offers to the blocks around it, one bit for each fact. They are listed in `blocks.rs` of `core`. */
    static StringJoiner sides() throws Exception {
        var tests = WallBlock.class.getDeclaredField("TEST_SHAPES_WALL");
        var post = WallBlock.class.getDeclaredField("TEST_SHAPE_POST");
        tests.setAccessible(true);
        post.setAccessible(true);
        var world = EmptyBlockGetter.INSTANCE;
        var at = BlockPos.ZERO;
        var all = new StringJoiner(", ");
        for (int id = 0; id < Block.BLOCK_STATE_REGISTRY.size(); id++) {
            var state = Block.BLOCK_STATE_REGISTRY.byId(id);
            int bits = 0;
            for (var side : Direction.values()) {
                if (state.isFaceSturdy(world, at, side, SupportType.FULL)) bits |= 1 << side.ordinal();
            }
            if (state.isFaceSturdy(world, at, Direction.DOWN, SupportType.CENTER)) bits |= 1 << 6;
            if (state.isFaceSturdy(world, at, Direction.UP, SupportType.CENTER)) bits |= 1 << 7;
            if (state.isFaceSturdy(world, at, Direction.UP, SupportType.RIGID)) bits |= 1 << 8;
            var shape = state.getCollisionShape(world, at);
            if (!shape.getFaceShape(Direction.UP).isEmpty()) bits |= 1 << 9;
            if (state.isSolid()) bits |= 1 << 10;
            var below = shape.getFaceShape(Direction.DOWN);
            int bit = 11;
            for (var side : new Direction[] {Direction.NORTH, Direction.EAST, Direction.SOUTH, Direction.WEST}) {
                if (covers(below, (VoxelShape) ((Map<?, ?>) tests.get(null)).get(side))) bits |= 1 << bit;
                bit++;
            }
            if (covers(below, (VoxelShape) post.get(null)) || state.is(BlockTags.WALL_POST_OVERRIDE)) bits |= 1 << bit;
            all.add("" + bits);
        }
        return all;
    }

    static boolean covers(VoxelShape shape, VoxelShape part) {
        return !Shapes.joinIsNotEmpty(part, shape, BooleanOp.ONLY_FIRST);
    }

    /** All states that give light, as rows of the first and the last state and the brightness. */
    static StringJoiner lights() {
        var rows = new StringJoiner(",\n");
        int first = 0, light = 0;
        for (int id = 0; id <= Block.BLOCK_STATE_REGISTRY.size(); id++) {
            var state = Block.BLOCK_STATE_REGISTRY.byId(id);
            int next = state == null ? 0 : state.getLightEmission();
            if (next == light) continue;
            if (light > 0) rows.add("[" + first + ", " + (id - 1) + ", " + light + "]");
            first = id;
            light = next;
        }
        return rows;
    }
}
