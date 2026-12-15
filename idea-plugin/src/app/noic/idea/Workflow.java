package app.noic.idea;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.io.IOException;
import java.net.URI;
import java.nio.file.Files;
import java.nio.file.InvalidPathException;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.nio.file.attribute.PosixFilePermissions;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.regex.Pattern;

final class Workflow {
    private static final Pattern ID = Pattern.compile("(?im)^\\*\\*Brook Requirement:\\*\\*\\s*"
            + "https://brook\\.pdd\\.net/requirement/([A-Z][A-Z0-9]*-\\d+)\\s*$");
    private static final Pattern LINK = Pattern.compile("\\[([^]\\n]+)]\\(([^)\\s]+)\\)");
    private final Path brook;
    private final Path home;

    record Link(String title, URI uri) {}
    record Session(String id, String title, String status, Path cwd) {}
    record Project(String id, Path active, List<Path> roots, List<Link> links, List<Session> sessions) {}

    Workflow(Path brook, Path home) {
        this.brook = brook;
        this.home = home;
    }

    static String start(Path workingDirectory) {
        return "cd '" + workingDirectory.toString().replace("'", "'\\''") + "' && noic --live";
    }

    private static List<Path> directories(Path folder) throws IOException {
        if (!Files.isDirectory(folder)) return List.of();
        try (var children = Files.list(folder)) {
            return children.filter(p -> Files.isDirectory(p, LinkOption.NOFOLLOW_LINKS)).sorted().toList();
        }
    }

    private static String read(Path file) throws IOException {
        return Files.isRegularFile(file, LinkOption.NOFOLLOW_LINKS) ? Files.readString(file) : "";
    }

    List<Project> find(Path selected) throws IOException {
        if (!Files.exists(selected)) return List.of();
        Path file = selected.toRealPath();
        var projects = new ArrayList<Project>();
        for (String phase : List.of("ing", "todo")) {
            for (Path ticket : directories(brook.resolve(phase))) {
                var roots = new LinkedHashSet<Path>();
                for (String row : read(ticket.resolve("airecord/WORKTREES.md")).lines().toList()) {
                    String[] cells = row.split("\\|");
                    if (cells.length < 7) continue;
                    String value = cells[3].replace("`", "").strip();
                    if (value.startsWith("~/")) value = System.getProperty("user.home") + value.substring(1);
                    try {
                        Path path = Path.of(value);
                        if (path.isAbsolute() && Files.exists(path.resolve(".git"))) roots.add(path.toRealPath());
                    } catch (InvalidPathException ignored) {
                        // An invalid row must not redirect the editor to another worktree.
                    }
                }
                Path active = roots.stream().filter(file::startsWith).max(Comparator.comparingInt(Path::getNameCount))
                        .orElse(null);
                if (active == null) continue;
                var match = ID.matcher(read(ticket.resolve("STATE.md")));
                if (!match.find()) continue;
                String id = match.group(1).toUpperCase(Locale.ROOT);
                var links = links(id, read(ticket.resolve("config.md")));
                projects.add(new Project(id, active, List.copyOf(roots), links, sessions(roots)));
            }
        }
        return projects;
    }

    private static List<Link> links(String id, String config) {
        var result = new LinkedHashSet<Link>();
        result.add(new Link("Brook · " + id, URI.create("https://brook.pdd.net/requirement/" + id)));
        var matcher = LINK.matcher(config);
        while (matcher.find()) {
            try {
                URI uri = URI.create(matcher.group(2));
                if (uri.getUserInfo() != null || uri.getHost() == null || uri.getPort() != -1) continue;
                String host = uri.getHost().toLowerCase(Locale.ROOT);
                boolean doc = "https".equals(uri.getScheme()) && (host.endsWith(".feishu.cn")
                        || host.equals("feishu.cn") || host.endsWith(".larksuite.com") || host.equals("note.pdd.net"));
                boolean note = "obsidian".equals(uri.getScheme()) && host.equals("open") && uri.getQuery() != null;
                if (doc || note) result.add(new Link(matcher.group(1), uri));
            } catch (IllegalArgumentException ignored) {
                // Markdown in the record can also refer to relative files and non-URI text.
            }
        }
        return List.copyOf(result);
    }

    private static JsonObject json(Path file) throws IOException {
        var value = JsonParser.parseString(read(file));
        return value.isJsonObject() ? value.getAsJsonObject() : new JsonObject();
    }

    private static String text(JsonObject data, String key) {
        var value = data.get(key);
        return value != null && value.isJsonPrimitive() ? value.getAsString() : "";
    }

    private List<Session> sessions(LinkedHashSet<Path> roots) throws IOException {
        var result = new ArrayList<Session>();
        for (Path dir : directories(home.resolve("sessions")).reversed()) {
            String id = dir.getFileName().toString();
            if (!id.matches("[A-Za-z0-9_-]+")) continue;
            try {
                JsonObject info = json(dir.resolve("session.json"));
                Path cwd = Path.of(text(info, "cwd"));
                if (!cwd.isAbsolute() || !Files.isDirectory(cwd)) continue;
                Path actual = cwd.toRealPath();
                if (roots.stream().noneMatch(actual::startsWith)) continue;
                String status = text(json(dir.resolve(".state/meta.json")), "status");
                result.add(new Session(id, text(info, "title"), status, actual));
            } catch (IOException | InvalidPathException | com.google.gson.JsonParseException ignored) {
                // A partially written or removed session must not hide the others.
            }
        }
        return List.copyOf(result);
    }

    void publish(Project project) throws IOException {
        // This projection is independent of the user's manual groups, and never includes document URLs or prompts.
        var root = new JsonObject();
        root.addProperty("id", project.id());
        root.addProperty("active", project.active().toString());
        var dirs = new JsonArray();
        project.roots().forEach(p -> dirs.add(p.toString()));
        root.add("roots", dirs);
        var ids = new JsonArray();
        project.sessions().forEach(s -> ids.add(s.id()));
        root.add("sessions", ids);
        Path dir = home.resolve("idea-projects");
        var ownerOnly = PosixFilePermissions.asFileAttribute(PosixFilePermissions.fromString("rwx------"));
        Files.createDirectories(dir, ownerOnly);
        Path file = dir.resolve(project.id() + ".json");
        String data = root.toString();
        if (data.equals(read(file))) return;
        Path tmp = Files.createTempFile(dir, "index-", ".tmp");
        try {
            Files.writeString(tmp, data);
            Files.move(tmp, file, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(tmp);
        }
    }
}
