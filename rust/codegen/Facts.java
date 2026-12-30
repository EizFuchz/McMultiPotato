import java.io.PrintStream;
import java.util.StringJoiner;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.EmptyBlockGetter;

/** Writes the facts about blocks and items that the official server's reports leave out. */
public class Facts {
    public static void main(String[] args) throws Exception {
        PrintStream out = new PrintStream(args[0], "UTF-8");
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();

        StringJoiner hardness = new StringJoiner(",\n"), tools = new StringJoiner(",\n");
        StringJoiner heights = new StringJoiner(",\n"), conductors = new StringJoiner(",\n");
        for (var block : BuiltInRegistries.BLOCK) {
            var name = BuiltInRegistries.BLOCK.getKey(block);
            hardness.add("\"" + name + "\": " + block.defaultDestroyTime());
            var shape = block.defaultBlockState().getCollisionShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO);
            heights.add("\"" + name + "\": " + (shape.isEmpty() ? 0 : shape.max(Direction.Axis.Y)));
            if (block.defaultBlockState().isRedstoneConductor(EmptyBlockGetter.INSTANCE, BlockPos.ZERO)) conductors.add("\"" + name + "\"");
            if (block.defaultBlockState().requiresCorrectToolForDrops()) tools.add("\"" + name + "\"");
        }
        StringJoiner leftovers = new StringJoiner(",\n");
        for (var item : BuiltInRegistries.ITEM) {
            var left = item.getCraftingRemainder();
            if (left == null) continue;
            var name = BuiltInRegistries.ITEM.getKey(item);
            leftovers.add("\"" + name + "\": \"" + left.item().getRegisteredName() + "\"");
        }
        out.println("{\"hardness\": {\n" + hardness + "},\n\"heights\": {\n" + heights + "},\n\"needs_tool\": [\n" + tools
            + "],\n\"conductors\": [\n" + conductors + "],\n\"crafting_leftovers\": {\n" + leftovers + "}}");
        out.close();
    }
}
