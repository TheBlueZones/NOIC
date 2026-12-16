package app.noic.idea;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParseException;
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
import java.util.HashSet;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import java.util.regex.Pattern;

final class Workflow {
    private static final Pattern GENERIC_ID = Pattern.compile(
            "(?im)^\\*\\*(?:Requirement|Ticket):\\*\\*\\s*([A-Z][A-Z0-9]*-\\d+)\\s*$");
    private static final Pattern TICKET_ID = Pattern.compile("[A-Z][A-Z0-9]*-\\d+");
    private static final Pattern LINK = Pattern.compile("\\[([^]\\n]+)]\\(([^)\\s]+)\\)");
    private static final List<String> ACTIVE_PHASES = List.of("ing", "todo");

    private final Config config;
    private final Path home;
    private final Pattern idPattern;

    record Config(Path recordsRoot, String ticketUrlBase, String ticketLabel, List<String> allowedDocHosts) {
        static Config load(Path userHome, Path profileHome, String envRecordsRoot, String envConfigPath) {
            Path configFile = envConfigPath != null && !envConfigPath.isBlank()
                    ? expandHome(envConfigPath.strip(), userHome)
                    : profileHome.resolve("idea-plugin.json");
            JsonObject data = new JsonObject();
            try {
                data = json(configFile);
            } catch (IOException | JsonParseException ignored) {
                // Missing or unreadable user config falls back to empty generic defaults.
            }
            Path recordsRoot = null;
            String rawRoot = envRecordsRoot != null && !envRecordsRoot.isBlank()
                    ? envRecordsRoot.strip()
                    : text(data, "records_root").strip();
            if (!rawRoot.isEmpty()) {
                try {
                    recordsRoot = expandHome(rawRoot, userHome);
                } catch (InvalidPathException ignored) {
                    recordsRoot = null;
                }
            }
            String urlBase = normalizeTicketUrlBase(text(data, "ticket_url_base").strip());
            String label = text(data, "ticket_label").strip();
            if (label.isEmpty()) label = "Requirement";
            var hosts = new ArrayList<String>();
            JsonElement rawHosts = data.get("allowed_doc_hosts");
            if (rawHosts != null && rawHosts.isJsonArray()) {
                for (JsonElement entry : rawHosts.getAsJsonArray()) {
                    if (entry != null && entry.isJsonPrimitive()) {
                        String host = entry.getAsString().strip().toLowerCase(Locale.ROOT);
                        if (!host.isEmpty()) hosts.add(host);
                    }
                }
            }
            return new Config(recordsRoot, urlBase, label, List.copyOf(hosts));
        }
    }

    record Link(String title, URI uri) {}
    record Session(String id, String title, String status, Path cwd) {}
    record Project(String id, Path active, List<Path> roots, List<Link> links, List<Session> sessions) {}

    Workflow(Config config, Path home) {
        this.config = config;
        this.home = home;
        this.idPattern = config.ticketUrlBase().isEmpty()
                ? GENERIC_ID
                : Pattern.compile("(?im)^\\*\\*[^*\\n]+:\\*\\*\\s*"
                        + Pattern.quote(config.ticketUrlBase()) + "([A-Z][A-Z0-9]*-\\d+)\\s*$");
    }

    Workflow(Path recordsRoot, Path home) {
        this(new Config(recordsRoot, "", "Requirement", List.of()), home);
    }

    boolean isConfigured() {
        return config.recordsRoot() != null;
    }

    static Path expandHome(String raw, Path userHome) {
        if (raw.equals("~")) return userHome;
        if (raw.startsWith("~/")) return userHome.resolve(raw.substring(2));
        return Path.of(raw);
    }

    static String start(Path workingDirectory) {
        return "cd '" + workingDirectory.toString().replace("'", "'\\''") + "' && noic --live";
    }

    private static String normalizeTicketUrlBase(String raw) {
        if (raw.isEmpty()) return "";
        String candidate = raw.endsWith("/") ? raw : raw + "/";
        try {
            URI uri = URI.create(candidate);
            if (!"https".equals(uri.getScheme()) || uri.getHost() == null || uri.getUserInfo() != null
                    || uri.getPort() != -1 || uri.getQuery() != null || uri.getFragment() != null) {
                return "";
            }
            return candidate;
        } catch (IllegalArgumentException ignored) {
            return "";
        }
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

    private String ticketId(String state) {
        var match = idPattern.matcher(state);
        return match.find() ? match.group(1).toUpperCase(Locale.ROOT) : null;
    }

    List<Project> find(Path selected) throws IOException {
        Path recordsRoot = config.recordsRoot();
        if (recordsRoot == null || !Files.isDirectory(recordsRoot) || selected == null || !Files.exists(selected)) {
            return List.of();
        }
        Path file = selected.toRealPath();
        Path userHome = Path.of(System.getProperty("user.home"));
        var projects = new ArrayList<Project>();
        for (String phase : ACTIVE_PHASES) {
            List<Path> tickets;
            try {
                tickets = directories(recordsRoot.resolve(phase));
            } catch (IOException ignored) {
                continue;
            }
            for (Path ticket : tickets) {
                try {
                    var roots = new LinkedHashSet<Path>();
                    for (String row : read(ticket.resolve("airecord/WORKTREES.md")).lines().toList()) {
                        String[] cells = row.split("\\|", -1);
                        if (cells.length < 7) continue;
                        String value = cells[3].replace("`", "").strip();
                        if (value.isEmpty()) continue;
                        try {
                            Path path = expandHome(value, userHome);
                            if (path.isAbsolute() && Files.exists(path.resolve(".git"))) roots.add(path.toRealPath());
                        } catch (InvalidPathException | IOException ignored) {
                            // An invalid or inaccessible row must not hide valid worktrees.
                        }
                    }
                    Path active = roots.stream().filter(file::startsWith)
                            .max(Comparator.comparingInt(Path::getNameCount))
                            .orElse(null);
                    if (active == null) continue;
                    String id = ticketId(read(ticket.resolve("STATE.md")));
                    if (id == null) continue;
                    var links = links(id, read(ticket.resolve("config.md")));
                    projects.add(new Project(id, active, List.copyOf(roots), links, sessions(roots)));
                } catch (IOException ignored) {
                    // One unreadable requirement directory must not block lookup of other requirements.
                }
            }
        }
        return projects;
    }

    private static boolean isAllowedHost(String host, List<String> allowedHosts) {
        for (String rule : allowedHosts) {
            if (rule.startsWith(".")) {
                String bare = rule.substring(1);
                if (host.equals(bare) || host.endsWith(rule)) return true;
            } else if (host.equals(rule)) {
                return true;
            }
        }
        return false;
    }

    private List<Link> links(String id, String configText) {
        var result = new LinkedHashSet<Link>();
        if (!config.ticketUrlBase().isEmpty()) {
            result.add(new Link(config.ticketLabel() + " · " + id, URI.create(config.ticketUrlBase() + id)));
        }
        var matcher = LINK.matcher(configText);
        while (matcher.find()) {
            try {
                URI uri = URI.create(matcher.group(2));
                if (uri.getUserInfo() != null || uri.getHost() == null || uri.getPort() != -1) continue;
                String host = uri.getHost().toLowerCase(Locale.ROOT);
                boolean doc = "https".equals(uri.getScheme()) && isAllowedHost(host, config.allowedDocHosts());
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

    private static boolean flag(JsonObject data, String key) {
        var value = data.get(key);
        return value != null && value.isJsonPrimitive() && value.getAsJsonPrimitive().isBoolean()
                && value.getAsBoolean();
    }

    private List<Session> sessions(LinkedHashSet<Path> roots) throws IOException {
        var result = new ArrayList<Session>();
        for (Path dir : directories(home.resolve("sessions")).reversed()) {
            String id = dir.getFileName().toString();
            if (!id.matches("[A-Za-z0-9_-]+")) continue;
            try {
                JsonObject info = json(dir.resolve("session.json"));
                if (flag(info, "archived")) continue;
                Path cwd = Path.of(text(info, "cwd"));
                if (!cwd.isAbsolute() || !Files.isDirectory(cwd)) continue;
                Path actual = cwd.toRealPath();
                if (roots.stream().noneMatch(actual::startsWith)) continue;
                String status = text(json(dir.resolve(".state/meta.json")), "status");
                result.add(new Session(id, text(info, "title"), status, actual));
            } catch (IOException | InvalidPathException | JsonParseException ignored) {
                // A partially written or removed session must not hide the others.
            }
        }
        return List.copyOf(result);
    }

    private Set<String> activeTicketIds() {
        Path recordsRoot = config.recordsRoot();
        if (recordsRoot == null || !Files.isDirectory(recordsRoot)) return null;
        var active = new HashSet<String>();
        for (String phase : ACTIVE_PHASES) {
            Path phaseDir = recordsRoot.resolve(phase);
            if (!Files.exists(phaseDir)) continue;
            List<Path> tickets;
            try {
                tickets = directories(phaseDir);
            } catch (IOException ignored) {
                return null;
            }
            for (Path ticket : tickets) {
                try {
                    String id = ticketId(read(ticket.resolve("STATE.md")));
                    if (id != null) active.add(id);
                } catch (IOException ignored) {
                    // Keep existing index entries intact when a ticket's STATE.md is temporarily unreadable.
                    return null;
                }
            }
        }
        return active;
    }

    void prune(String keepId) {
        Set<String> active = activeTicketIds();
        if (active == null) return;
        if (keepId != null) active.add(keepId);
        Path dir = home.resolve("idea-projects");
        if (!Files.isDirectory(dir)) return;
        try (var entries = Files.list(dir)) {
            for (Path file : entries.toList()) {
                if (!Files.isRegularFile(file, LinkOption.NOFOLLOW_LINKS)) continue;
                String name = file.getFileName().toString();
                if (!name.endsWith(".json")) continue;
                String stem = name.substring(0, name.length() - 5);
                if (TICKET_ID.matcher(stem).matches() && !active.contains(stem)) {
                    Files.deleteIfExists(file);
                }
            }
        } catch (IOException ignored) {
            // Best-effort cleanup of completed requirement projections.
        }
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
        if (!data.equals(read(file))) {
            Path tmp = Files.createTempFile(dir, "index-", ".tmp");
            try {
                Files.writeString(tmp, data);
                Files.move(tmp, file, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
            } finally {
                Files.deleteIfExists(tmp);
            }
        }
        prune(project.id());
    }
}
