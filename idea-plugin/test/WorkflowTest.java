package app.noic.idea;

import com.google.gson.JsonParser;
import com.intellij.openapi.wm.ToolWindowFactory;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;

public final class WorkflowTest {
    private static void git(Path root, String... args) throws Exception {
        var cmd = new ArrayList<>(List.of("git", "-c", "user.email=test@example.org", "-c", "user.name=Test",
                "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"));
        cmd.addAll(List.of(args));
        if (new ProcessBuilder(cmd).directory(root.toFile()).inheritIO().start().waitFor() != 0) {
            throw new AssertionError("Git setup failed");
        }
    }

    public static void main(String[] args) throws Exception {
        if (args.length == 1) {
            run(Path.of(args[0]).toRealPath());
            return;
        }
        Class<?> factory = Class.forName("app.noic.idea.NoicWindow");
        assert factory.getDeclaredConstructor().newInstance() instanceof ToolWindowFactory;
        Path root = Files.createTempDirectory("noic-idea").toRealPath();
        try {
            run(root);
        } finally {
            try (var files = Files.walk(root)) {
                for (Path file : files.sorted(Comparator.reverseOrder()).toList()) Files.delete(file);
            }
        }
    }

    private static void run(Path root) throws Exception {
        Path records = root.resolve("records"), home = root.resolve("home");
        Files.createDirectories(home);
        Path ticket = Files.createDirectories(records.resolve("ing/ws-test-7-example"));
        Path a = root.resolve("one 'repo"), b = root.resolve("two");
        StringBuilder manifest = new StringBuilder(
                "| 仓库 | 主仓路径 | Worktree 路径 | 分支 | HEAD | Upstream |\n");
        int n = 0;
        for (Path tree : List.of(a, b)) {
            Path repo = Files.createDirectories(root.resolve("repo" + ++n));
            git(repo, "init", "-q");
            git(repo, "commit", "--allow-empty", "-qm", "base");
            git(repo, "worktree", "add", "-q", "--detach", tree.toString());
            // Include one row with an empty trailing Upstream cell (`||`) to verify split("-1") retention.
            String tail = n == 1 ? "" : "u";
            manifest.append("| `R` | `").append(repo).append("` | `").append(tree)
                    .append("` | `b` | `h` |").append(tail).append("|\n");
            Path session = Files.createDirectories(home.resolve("sessions/session-" + n));
            Files.writeString(session.resolve("session.json"), "{\"title\":\"Test\",\"cwd\":\"" + tree + "\"}");
            Files.writeString(Files.createDirectories(session.resolve(".state")).resolve("meta.json"),
                    "{\"status\":\"replied\"}");
        }
        // Archived sessions must never appear in the plugin or published index.
        Path archived = Files.createDirectories(home.resolve("sessions/session-archived"));
        Files.writeString(archived.resolve("session.json"),
                "{\"title\":\"Old\",\"cwd\":\"" + a + "\",\"archived\":true}");
        Files.writeString(Files.createDirectories(archived.resolve(".state")).resolve("meta.json"),
                "{\"status\":\"replied\"}");

        // A broken symlink row in another ticket must not abort lookup for valid tickets.
        Path broken = Files.createDirectories(records.resolve("ing/ws-broken"));
        Path dangling = root.resolve("dangling");
        Files.createSymbolicLink(dangling, root.resolve("does-not-exist"));
        Files.createDirectories(broken.resolve("airecord"));
        Files.writeString(broken.resolve("airecord/WORKTREES.md"),
                "| `R` | `/repo` | `" + dangling + "` | `b` | `h` | `u` |\n");
        Files.writeString(broken.resolve("STATE.md"),
                "**Requirement:** https://tracker.example.invalid/requirement/BROKEN-1");

        Files.createDirectories(ticket.resolve("airecord"));
        Files.writeString(ticket.resolve("airecord/WORKTREES.md"), manifest);
        Files.writeString(ticket.resolve("STATE.md"),
                "**Requirement:** https://tracker.example.invalid/requirement/TEST-7");
        Files.writeString(ticket.resolve("config.md"), """
                | TEST-7 | 文档 | [方案](https://docs.example.invalid/docx/one) | |
                [子域](https://team.wiki.example.invalid/page/2)
                [笔记](obsidian://open?vault=work&file=a)
                [不允许](obsidian://new?vault=work&file=a)
                [外站](https://docs.example.invalid.other/1)
                [本地](file:///private/test)
                """);
        Files.writeString(Files.createDirectories(home.resolve("sessions/unrelated")).resolve("session.json"),
                "{\"cwd\":\"" + b + "-other\"}");
        Files.writeString(Files.createDirectories(home.resolve("sessions/invalid")).resolve("session.json"), "bad");

        // Unconfigured defaults return no matches cleanly without reading any hardcoded company path.
        Workflow.Config emptyConfig = Workflow.Config.load(root, root.resolve("empty-home"), null, null);
        assert emptyConfig.recordsRoot() == null && emptyConfig.allowedDocHosts().isEmpty();
        assert !new Workflow(emptyConfig, home).isConfigured();
        assert new Workflow(emptyConfig, home).find(a).isEmpty();

        // User-local config file drives records_root, ticket URL base, and allowed doc hosts.
        Files.writeString(home.resolve("idea-plugin.json"), """
                {
                  "records_root": "~/records",
                  "ticket_url_base": "https://tracker.example.invalid/requirement",
                  "ticket_label": "Ticket",
                  "allowed_doc_hosts": ["docs.example.invalid", ".wiki.example.invalid"]
                }
                """);
        Workflow.Config loaded = Workflow.Config.load(root, home, null, null);
        assert loaded.recordsRoot().equals(records);
        assert loaded.ticketUrlBase().equals("https://tracker.example.invalid/requirement/");
        assert loaded.ticketLabel().equals("Ticket");
        assert loaded.allowedDocHosts().size() == 2;

        // NOIC_RECORDS_ROOT overrides records_root in idea-plugin.json, expanding leading ~/.
        Workflow.Config overridden = Workflow.Config.load(root, home, "~/other-records", null);
        assert overridden.recordsRoot().equals(root.resolve("other-records"));

        var lookup = new Workflow(loaded, home);
        var left = lookup.find(Files.createFile(a.resolve("Class.java"))).getFirst();
        var right = lookup.find(b).getFirst();
        assert left.id().equals("TEST-7") && left.active().equals(a) && right.active().equals(b);
        assert left.roots().size() == 2;
        assert left.sessions().equals(right.sessions()) && right.sessions().size() == 2;
        assert left.sessions().stream().noneMatch(s -> s.id().equals("session-archived"));
        assert left.sessions().stream().allMatch(s -> s.status().equals("replied"));
        assert left.links().size() == 4 && left.links().equals(right.links());
        assert left.links().getFirst().title().equals("Ticket · TEST-7");
        assert lookup.find(root.resolve("two-other")).isEmpty();
        assert lookup.find(Files.createDirectories(root.resolve("two-other"))).isEmpty();

        Path shared = Files.createDirectories(records.resolve("ing/ws-test-8"));
        Files.writeString(shared.resolve("STATE.md"),
                "**Requirement:** https://tracker.example.invalid/requirement/TEST-8");
        Files.writeString(Files.createDirectories(shared.resolve("airecord")).resolve("WORKTREES.md"), manifest);
        assert lookup.find(a).size() == 2;
        assert Workflow.start(a).contains("'\\''") && Workflow.start(a).endsWith(" && noic --live");

        // Publish both TEST-7 and TEST-8, then verify stale index pruning when TEST-8 leaves ing/todo.
        var sharedProject = lookup.find(a).stream().filter(p -> p.id().equals("TEST-8")).findFirst().orElseThrow();
        lookup.publish(left);
        lookup.publish(sharedProject);
        assert Files.exists(home.resolve("idea-projects/TEST-8.json"));

        // Move TEST-8 out of ing/ into done/ and republish TEST-7: TEST-8.json must be pruned.
        Path doneDir = Files.createDirectories(records.resolve("done"));
        Files.move(shared, doneDir.resolve("ws-test-8"));
        lookup.publish(right);
        assert !Files.exists(home.resolve("idea-projects/TEST-8.json"));

        Path index = home.resolve("idea-projects/TEST-7.json");
        var data = JsonParser.parseString(Files.readString(index)).getAsJsonObject();
        assert data.get("active").getAsString().equals(b.toString());
        assert data.getAsJsonArray("sessions").size() == 2;
        assert data.getAsJsonArray("roots").size() == 2;
        assert !Files.readString(index).contains("example.invalid")
                && !Files.exists(home.resolve("native-projects.json"));
        assert Files.readString(home.resolve("sessions/session-1/session.json")).contains(a.toString());

        // Generic STATE.md without ticket_url_base still matches **Requirement:** <ID> with no tracker link.
        Path genericRoot = Files.createDirectories(root.resolve("generic"));
        Path genericTicket = Files.createDirectories(genericRoot.resolve("todo/req-9"));
        Files.createDirectories(genericTicket.resolve("airecord"));
        Files.writeString(genericTicket.resolve("airecord/WORKTREES.md"), manifest);
        Files.writeString(genericTicket.resolve("STATE.md"), "**Requirement:** REQ-9");
        var generic = new Workflow(genericRoot, home).find(a).getFirst();
        assert generic.id().equals("REQ-9") && generic.links().isEmpty();

        System.out.println("OK: config, worktrees, sessions, archived filter, links, pruning and isolation");
    }
}
