use super::*;

const PAGES: [(&str, &str); 5] = [
    ("chat", "账号与连接"),
    ("sun", "外观"),
    ("flow", "图表与画布"),
    ("keyboard", "快捷键"),
    ("layers", "关于 NOIC"),
];

impl App {
    pub(super) fn open_preferences(&mut self) {
        self.show_settings = true;
        self.preference = 0;
        self.bridge.go(Action::Settings);
    }

    pub(super) fn preferences(&mut self, ctx: &Context) {
        if !egui::Popup::is_any_open(ctx)
            && ctx.memory(|m| m.top_modal_layer().is_none())
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            self.show_settings = false;
        }
        egui::SidePanel::left("preferences")
            .exact_width(247.)
            .resizable(false)
            .frame(Frame::new().fill(self.palette.side).inner_margin(18))
            .show(ctx, |ui| {
                if ui
                    .add(caption(ui, "back", "返回对话").frame_when_inactive(false))
                    .clicked()
                {
                    self.show_settings = false;
                }
                ui.add_space(34.);
                ui.label(RichText::new(" 设置").strong().size(24.));
                ui.add_space(25.);
                for (i, (icon, label)) in PAGES.iter().enumerate() {
                    if ripple::nav(ui, icon, label, "", self.preference == i) {
                        self.preference = i;
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        self.logo(ui, 80.);
                        ui.small(format!("v{}", env!("CARGO_PKG_VERSION")));
                    });
                });
            });
        egui::TopBottomPanel::top("settings-heading")
            .exact_height(65.)
            .frame(Frame::new().inner_margin(18).fill(self.palette.base))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(PAGES[self.preference].1);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if tool(ui, "close", "关闭设置") {
                            self.show_settings = false;
                        }
                    });
                });
            });
        egui::CentralPanel::default()
            .frame(Frame::new().inner_margin(20).fill(self.palette.base))
            .show(ctx, |ui| {
                let height = ui.available_height();
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.add_space(((height - 515.) * 0.42).max(18.));
                    centered(ui, if self.preference == 0 { 376. } else { 510. }, |ui| {
                        ui.spacing_mut().item_spacing.y = 13.;
                        if !self.error.is_empty() && !self.error.starts_with("Not signed in") {
                            show_error(ui, &self.error);
                        }
                        match self.preference {
                            0 => self.connection(ui),
                            1 => {
                                ui.heading("外观");
                                ui.horizontal(|ui| {
                                    for (value, label) in
                                        [("light", "浅色"), ("dark", "深色"), ("system", "跟随系统")]
                                    {
                                        if ui.selectable_label(self.home["theme"] == value, label).clicked() {
                                            self.bridge.go(Action::Global(
                                                "settings",
                                                json!({"key":"web_theme","value":value}),
                                            ));
                                        }
                                    }
                                });
                            }
                            2 => {
                                ui.heading("图表与画布");
                                ui.checkbox(&mut self.auto, "发送时附加绘图偏好");
                                ui.weak(diagram::GUIDE);
                                ui.label("此选项只影响本次启动发送的消息，关闭后仍可预览回复中的图表。");
                                ui.label("图表在本机渲染；对话消息仍会发送至所选模型服务。");
                                if ui.add(caption(ui, "flow", "打开离线画布")).clicked() {
                                    self.show_settings = false;
                                    self.cards.open_studio(0);
                                }
                            }
                            3 => {
                                ui.heading("快捷键");
                                for (key, title) in [
                                    ("N", "新建对话"),
                                    ("B", "展开或收起侧栏"),
                                    ("K", "搜索对话"),
                                    ("Enter", "发送消息"),
                                    ("S", "保存当前项目文件"),
                                ] {
                                    ui.horizontal(|ui| {
                                        ui.label(title);
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.monospace(format!(
                                                "{} {key}",
                                                if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" }
                                            ));
                                        });
                                    });
                                }
                            }
                            _ => {
                                self.logo(ui, 138.);
                                ui.strong(format!("NOIC  {}", env!("CARGO_PKG_VERSION")));
                                ui.weak("会话目录");
                                ui.label(text(&self.settings["paths"]["sessions"]));
                            }
                        }
                    });
                });
            });
    }

    fn connection(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            self.logo(ui, 123.);
            ui.add_space(19.);
            ui.label(RichText::new("连接你的模型").strong().size(26.));
            ui.weak("登录后开始对话，或先使用离线画布。");
            ui.add_space(13.);
            if self.settings.is_null() {
                ui.spinner();
            }
            for row in rows(&self.settings["credentials"])
                .iter()
                .filter(|row| row["present"] == true)
            {
                let active = self.settings["current"] == row["id"];
                if ui.selectable_label(active, text(&row["label"])).clicked() && !active {
                    self.bridge.go(Action::Global("provider", json!({"service":row["id"]})));
                }
            }
            if self.home["ready"] == true {
                ui.weak(format!(
                    "{} · {} · 对新会话生效",
                    text(&self.settings["provider"]),
                    text(&self.settings["model"])
                ));
            }
            let button = Button::image_and_text(
                ripple::icon(ui, "external", self.palette.base, 16.),
                RichText::new("使用 ChatGPT 登录").color(self.palette.base).strong(),
            )
            .fill(self.palette.action);
            if ui.add_sized([ui.available_width(), 46.], button).clicked() {
                self.bridge.go(Action::Global("login", json!({"service":"chatgpt"})));
            }
            let signin = &self.settings["signin"];
            if signin["error"].is_string() {
                ui.label("上次登录未完成，请重试。");
            } else if let Some(url) = login_url(signin) {
                ui.hyperlink_to("打开 OpenAI 授权页", url);
                ui.weak("在浏览器中完成授权，再点「刷新连接」选择 ChatGPT。");
            }
            if ui
                .add_sized(
                    [ui.available_width(), 45.],
                    caption(ui, "keyboard", "使用 API 密钥")
                        .fill(self.palette.base)
                        .stroke(Stroke::new(1., self.palette.border)),
                )
                .clicked()
            {
                self.show_key = !self.show_key;
            }
            if self.show_key {
                ui.label("保存在本机凭据库，作为新会话的默认连接。");
                let services = rows(&self.settings["credentials"]);
                let selected = services
                    .iter()
                    .find(|r| r["id"] == self.key_service)
                    .and_then(|r| r["label"].as_str())
                    .unwrap_or(&self.key_service);
                egui::ComboBox::from_id_salt("credential")
                    .width(ui.available_width())
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        for row in services {
                            if text(&row["label"]).ends_with(" API key") {
                                ui.selectable_value(
                                    &mut self.key_service,
                                    text(&row["id"]).into(),
                                    text(&row["label"]),
                                );
                            }
                        }
                    });
                ui.add(
                    TextEdit::singleline(&mut self.key_input)
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::symmetric(12, 10))
                        .password(true)
                        .hint_text("API 密钥"),
                );
                if ui
                    .add_enabled(
                        !self.key_input.trim().is_empty(),
                        Button::new("保存并使用").min_size(vec2(ui.available_width(), 38.)),
                    )
                    .clicked()
                {
                    let key = std::mem::take(&mut self.key_input);
                    self.bridge.go(Action::Global(
                        "login",
                        json!({"service":self.key_service,"key":key,"default":true}),
                    ));
                }
            }
            if ui
                .add(caption(ui, "refresh", "刷新连接").frame_when_inactive(false))
                .clicked()
            {
                self.bridge.go(Action::Settings);
                self.bridge.go(Action::Refresh);
            }
            ui.separator();
            if ui
                .add(
                    caption(ui, "flow", "先体验离线画布")
                        .fill(self.palette.tint)
                        .min_size(vec2(180., 38.)),
                )
                .clicked()
            {
                self.show_settings = false;
                self.cards.open_studio(0);
            }
            ui.small("离线绘图无需登录。图表在本机渲染。");
        });
    }
}
