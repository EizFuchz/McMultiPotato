import java.io.PrintStream;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Proxy;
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
import net.minecraft.world.level.BlockGetter;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.LevelReader;
import net.minecraft.world.level.WorldDataConfiguration;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LiquidBlockContainer;
import net.minecraft.world.level.block.SpreadingSnowyBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.material.FlowingFluid;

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
        for (var block : BuiltInRegistries.BLOCK) {
            var name = BuiltInRegistries.BLOCK.getKey(block);
            hardness.add("\"" + name + "\": " + block.defaultDestroyTime());
            resistances.add("\"" + name + "\": " + block.getExplosionResistance());
            var shape = block.defaultBlockState().getCollisionShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO);
            heights.add("\"" + name + "\": " + (shape.isEmpty() ? 0 : shape.max(Direction.Axis.Y)));
            if (block.defaultBlockState().isRedstoneConductor(EmptyBlockGetter.INSTANCE, BlockPos.ZERO)) conductors.add("\"" + name + "\"");
            if (block.defaultBlockState().requiresCorrectToolForDrops()) tools.add("\"" + name + "\"");
            fluids.add("\"" + name + "\": [" + openSides(block) + ", " + (block instanceof LiquidBlockContainer) + ", " + isWashedAway(block) + "]");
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
        out.println("{\"hardness\": {\n" + hardness + "},\n\"resistances\": {\n" + resistances + "},\n\"heights\": {\n" + heights + "},\n\"needs_tool\": [\n" + tools
            + "],\n\"conductors\": [\n" + conductors + "],\n\"crafting_leftovers\": {\n" + leftovers
            + "},\n\"shades\": [\n" + shades + "],\n\"fluids\": {\n" + fluids + "},\n\"supports\": {\n" + supports + "},\n\"lights\": [\n" + lights() + "]}");
        out.close();
        System.exit(0);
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
