import java.io.IOException;
import java.util.Map;
import org.gamechecker.GameChecker;

/** java -Dgamechecker.lib=.../libgamechecker.so -cp . Example ROM... */
public class Example {
    public static void main(String[] args) throws IOException {
        int status = 0;
        try (GameChecker gc = new GameChecker()) {
            System.out.println("gamechecker " + GameChecker.libraryVersion());
            for (String path : args) {
                Map<String, Object> g = gc.identify(path);
                @SuppressWarnings("unchecked")
                Map<String, Object> sys = (Map<String, Object>) g.get("system");
                System.out.printf("%-10s %-10s %s%n", g.get("certainty"), sys.get("id"), g.get("name"));
                if (!gc.artwork(g).containsKey("boxart")) status = 1;
            }
            try {
                gc.identify("/nonexistent/file.gba");
                status = 1;
            } catch (IOException expected) {
                System.out.println("missing file: " + expected.getMessage());
            }
        }
        System.out.println(GameChecker.systemIcons("snes", "monochrome").get("game"));
        System.exit(status);
    }
}
