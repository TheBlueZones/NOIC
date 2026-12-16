package app.noic.idea;

import com.intellij.ide.BrowserUtil;
import com.intellij.openapi.application.ApplicationManager;
import com.intellij.openapi.fileEditor.FileEditorManager;
import com.intellij.openapi.fileEditor.FileEditorManagerEvent;
import com.intellij.openapi.fileEditor.FileEditorManagerListener;
import com.intellij.openapi.ide.CopyPasteManager;
import com.intellij.openapi.project.DumbAware;
import com.intellij.openapi.project.Project;
import com.intellij.openapi.util.Disposer;
import com.intellij.openapi.wm.ToolWindow;
import com.intellij.openapi.wm.ToolWindowFactory;
import com.intellij.ui.components.JBScrollPane;
import com.intellij.ui.content.ContentFactory;
import java.awt.BorderLayout;
import java.awt.Component;
import java.awt.Desktop;
import java.awt.datatransfer.StringSelection;
import java.io.IOException;
import java.nio.file.InvalidPathException;
import java.nio.file.Path;
import java.util.List;
import javax.swing.BorderFactory;
import javax.swing.Box;
import javax.swing.BoxLayout;
import javax.swing.JButton;
import javax.swing.JLabel;
import javax.swing.JPanel;
import javax.swing.SwingUtilities;
import javax.swing.Timer;

public final class NoicWindow implements ToolWindowFactory, DumbAware {
    @Override
    public void createToolWindowContent(Project project, ToolWindow window) {
        var owner = Disposer.newDisposable();
        var panel = new Panel(project);
        var content = ContentFactory.getInstance().createContent(panel.view, "", false);
        content.setDisposer(owner);
        window.getContentManager().addContent(content);
        project.getMessageBus().connect(owner).subscribe(FileEditorManagerListener.FILE_EDITOR_MANAGER,
                new FileEditorManagerListener() {
                    @Override
                    public void selectionChanged(FileEditorManagerEvent event) {
                        panel.refresh();
                    }
                });
        Timer timer = new Timer(8000, e -> panel.refresh());
        Disposer.register(owner, () -> {
            panel.disposed = true;
            timer.stop();
        });
        panel.view.addHierarchyListener(e -> {
            if (panel.view.isShowing() && !timer.isRunning()) {
                timer.start();
                panel.refresh();
            } else if (!panel.view.isShowing()) {
                timer.stop();
            }
        });
        if (panel.view.isShowing()) {
            timer.start();
            panel.refresh();
        }
    }

    private static final class Panel {
        private final Project project;
        private final Workflow workflow;
        private final JPanel view = new JPanel(new BorderLayout());
        private final JPanel rows = new JPanel();
        private final JLabel status = new JLabel("正在读取需求…");
        private String choice;
        private volatile long generation;
        private volatile boolean disposed;
        private Workflow.Project shown;
        private List<Workflow.Project> shownCandidates;

        Panel(Project project) {
            this.project = project;
            Path userHome = Path.of(System.getProperty("user.home"));
            String profileEnv = System.getenv("NOIC_HOME");
            Path profile = profileEnv == null || profileEnv.isBlank()
                    ? userHome.resolve(".noic")
                    : Workflow.expandHome(profileEnv.strip(), userHome);
            Workflow.Config config = Workflow.Config.load(
                    userHome,
                    profile,
                    System.getenv("NOIC_RECORDS_ROOT"),
                    System.getenv("NOIC_IDEA_CONFIG"));
            workflow = new Workflow(config, profile);
            rows.setLayout(new BoxLayout(rows, BoxLayout.Y_AXIS));
            rows.setBorder(BorderFactory.createEmptyBorder(10, 10, 10, 10));
            JPanel bar = new JPanel(new BorderLayout());
            bar.add(status);
            JButton reload = new JButton("刷新");
            reload.addActionListener(e -> reload());
            bar.add(reload, BorderLayout.EAST);
            view.add(bar, BorderLayout.NORTH);
            view.add(new JBScrollPane(rows));
        }

        void reload() {
            choice = null;
            shown = null;
            shownCandidates = null;
            refresh();
        }

        private Path selectedPath() {
            var files = FileEditorManager.getInstance(project).getSelectedFiles();
            if (files.length > 0 && files[0].isInLocalFileSystem()) {
                try {
                    return files[0].toNioPath();
                } catch (UnsupportedOperationException | InvalidPathException ignored) {
                    // Virtual or non-NIO editor tabs fall back to the project base directory.
                }
            }
            if (project.getBasePath() != null) {
                try {
                    return Path.of(project.getBasePath());
                } catch (InvalidPathException ignored) {
                    return null;
                }
            }
            return null;
        }

        void refresh() {
            if (disposed || project.isDisposed() || !view.isShowing()) return;
            Path current = selectedPath();
            if (current == null) return;
            long request = ++generation;
            String chosen = choice;
            ApplicationManager.getApplication().executeOnPooledThread(() -> {
                try {
                    var candidates = workflow.find(current);
                    var result = candidates.size() == 1 ? candidates.getFirst() : candidates.stream()
                            .filter(item -> item.id().equals(chosen)).findFirst().orElse(null);
                    SwingUtilities.invokeLater(() -> {
                        if (disposed || request != generation || !view.isShowing()) return;
                        if (result == null && chosen != null) choice = null;
                        render(candidates, result);
                        if (result == null) return;
                        ApplicationManager.getApplication().executeOnPooledThread(() -> {
                            try {
                                synchronized (workflow) {
                                    if (!disposed && request == generation) workflow.publish(result);
                                }
                            } catch (IOException e) {
                                SwingUtilities.invokeLater(() -> {
                                    if (!disposed && request == generation) status.setText("会话索引写入失败");
                                });
                            }
                        });
                    });
                } catch (IOException | RuntimeException e) {
                    problem(request, "读取失败，请核对工作树与权限");
                }
            });
        }

        void problem(long request, String message) {
            SwingUtilities.invokeLater(() -> {
                if (!disposed && request == generation) {
                    shown = null;
                    shownCandidates = null;
                    rows.removeAll();
                    status.setText(message);
                    view.revalidate();
                    view.repaint();
                }
            });
        }

        void button(String title, String detail, Runnable action) {
            JButton item = new JButton();
            item.putClientProperty("html.disable", true);
            item.setText(title);
            item.setAlignmentX(Component.LEFT_ALIGNMENT);
            item.setToolTipText(detail);
            item.addActionListener(e -> action.run());
            rows.add(item);
            rows.add(Box.createVerticalStrut(5));
        }

        void copy(String text) {
            CopyPasteManager.getInstance().setContents(new StringSelection(text));
            status.setText("已复制，请在终端粘贴");
        }

        void render(List<Workflow.Project> candidates, Workflow.Project result) {
            if (result != null && result.equals(shown)) return;
            if (result == null && shown == null && candidates.equals(shownCandidates)) return;
            shown = result;
            shownCandidates = result == null ? candidates : null;
            rows.removeAll();
            if (result == null) {
                if (!workflow.isConfigured()) {
                    status.setText("未配置需求目录（~/.noic/idea-plugin.json）");
                } else {
                    status.setText(candidates.isEmpty() ? "未匹配到工作树" : "请选择当前需求");
                }
                for (var candidate : candidates) {
                    button(candidate.id(), candidate.active().toString(), () -> {
                        choice = candidate.id();
                        refresh();
                    });
                }
            } else {
                status.setText(result.id() + " · " + result.active().getFileName());
                rows.add(new JLabel("工作树 · 复制新会话命令"));
                for (var tree : result.roots()) {
                    String prefix = tree.equals(result.active()) ? "当前 · " : "";
                    button(prefix + tree.getFileName(), tree.toString(), () -> copy(Workflow.start(tree)));
                }
                rows.add(new JLabel("需求与文档"));
                for (var link : result.links()) {
                    button(link.title(), link.uri().toString(), () -> {
                        try {
                            if ("obsidian".equals(link.uri().getScheme())) {
                                if (!Desktop.isDesktopSupported()) throw new IOException("Desktop browse unavailable");
                                Desktop.getDesktop().browse(link.uri());
                            } else {
                                BrowserUtil.browse(link.uri());
                            }
                        } catch (IOException | RuntimeException e) {
                            status.setText("无法打开链接，请检查关联应用");
                        }
                    });
                }
                rows.add(new JLabel("会话 · 复制接续命令"));
                for (var session : result.sessions()) {
                    String title = session.title().isBlank() ? session.id() : session.title();
                    String label = session.status().isBlank() ? title : session.status() + " · " + title;
                    button(label, session.cwd().toString(), () -> copy("noic --live --resume " + session.id()));
                }
            }
            rows.revalidate();
            rows.repaint();
        }
    }
}
