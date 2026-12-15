package app.noic.idea;

import com.google.gson.JsonParser;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Comparator;
import java.util.List;

public final class WorkflowTest {
    private static void git(Path root, String... args) throws Exception {
        var cmd = new java.util.ArrayList<>(List.of("git", "-c", "user.email=test@example.org", "-c", "user.name=Test",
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
        assert factory.getDeclaredConstructor().newInstance() instanceof com.intellij.openapi.wm.ToolWindowFactory;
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
        Path brook = root.resolve("brook"), home = root.resolve("home");
        Path ticket = Files.createDirectories(brook.resolve("ing/ws-test-7-example"));
        Path a = root.resolve("one 'repo"), b = root.resolve("two");
        StringBuilder manifest = new StringBuilder(
                "| 仓库 | 主仓路径 | Worktree 路径 | 分支 | HEAD | Upstream |\n");
        int n = 0;
        for (Path tree : List.of(a, b)) {
            Path repo = Files.createDirectories(root.resolve("repo" + ++n));
            git(repo, "init", "-q");
            git(repo, "commit", "--allow-empty", "-qm", "base");
            git(repo, "worktree", "add", "-q", "--detach", tree.toString());
            manifest.append("| `R` | `").append(repo).append("` | `").append(tree).append("` | `b` | `h` | `u` |\n");
            Path session = Files.createDirectories(home.resolve("sessions/session-" + n));
            Files.writeString(session.resolve("session.json"), "{\"title\":\"Test\",\"cwd\":\"" + tree + "\"}");
            Files.writeString(Files.createDirectories(session.resolve(".state")).resolve("meta.json"),
                    "{\"status\":\"replied\"}");
        }
        Files.createDirectories(ticket.resolve("airecord"));
        Files.writeString(ticket.resolve("airecord/WORKTREES.md"), manifest);
        Files.writeString(ticket.resolve("STATE.md"),
                "**Brook Requirement:** https://brook.pdd.net/requirement/TEST-7");
        Files.writeString(ticket.resolve("config.md"), """
                | TEST-7 | 飞书 | [方案](https://test.feishu.cn/docx/one) | |
                [笔记](obsidian://open?vault=work&file=a)
                [不允许](obsidian://new?vault=work&file=a)
                [外站](https://test.feishu.cn.invalid/1)
                [本地](file:///private/test)
                """);
        Files.writeString(Files.createDirectories(home.resolve("sessions/unrelated")).resolve("session.json"),
                "{\"cwd\":\"" + b + "-other\"}");
        Files.writeString(Files.createDirectories(home.resolve("sessions/invalid")).resolve("session.json"), "bad");
        var lookup = new Workflow(brook, home);
        var left = lookup.find(Files.createFile(a.resolve("Class.java"))).getFirst();
        var right = lookup.find(b).getFirst();
        assert left.id().equals("TEST-7") && left.active().equals(a) && right.active().equals(b);
        assert left.roots().size() == 2;
        assert left.sessions().equals(right.sessions()) && right.sessions().size() == 2;
        assert left.sessions().stream().allMatch(s -> s.status().equals("replied"));
        assert left.links().size() == 3 && left.links().equals(right.links());
        assert lookup.find(root.resolve("two-other")).isEmpty();
        assert lookup.find(Files.createDirectories(root.resolve("two-other"))).isEmpty();
        Path shared = Files.createDirectories(brook.resolve("ing/ws-test-8"));
        Files.writeString(shared.resolve("STATE.md"),
                "**Brook Requirement:** https://brook.pdd.net/requirement/TEST-8");
        Files.writeString(Files.createDirectories(shared.resolve("airecord")).resolve("WORKTREES.md"), manifest);
        assert lookup.find(a).size() == 2;
        assert Workflow.start(a).contains("'\\''") && Workflow.start(a).endsWith(" && noic --live");
        lookup.publish(left);
        lookup.publish(right);
        Path index = home.resolve("idea-projects/TEST-7.json");
        var data = JsonParser.parseString(Files.readString(index)).getAsJsonObject();
        assert data.get("active").getAsString().equals(b.toString());
        assert data.getAsJsonArray("sessions").size() == 2;
        assert data.getAsJsonArray("roots").size() == 2;
        assert !Files.readString(index).contains("feishu") && !Files.exists(home.resolve("native-projects.json"));
        assert Files.readString(home.resolve("sessions/session-1/session.json")).contains(a.toString());
        System.out.println("OK: real worktrees, shared sessions, status, links, active root and directory isolation");
    }
}
