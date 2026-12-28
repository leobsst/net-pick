//! Content of the four pages.

use std::{cmp::Reverse, collections::BTreeMap};

use gpui::{
    Context, Div, KeyDownEvent, PathPromptOptions, SharedString, Stateful, div, prelude::*, px, rgb, uniform_list,
};

use super::{
    NetPick,
    chart::{Series, chart, value_at},
    theme::*,
};
use crate::{
    apps,
    i18n::texts,
    ipc::AppUsage,
    model::{ANY_VPN, AppId, Config, IfaceKey, Kind, Spread},
    monitor::Rate,
};

const RANGES: [(usize, &str); 3] = [(60, "1 min"), (300, "5 min"), (900, "15 min")];

struct Row {
    id: AppId,
    name: String,
    rate: f64,
    active: bool,
    ruled: bool,
}

fn total_rate(usage: &AppUsage) -> f64 {
    usage.links.iter().map(|l| l.rx_rate + l.tx_rate).sum()
}

fn is_active(usage: &AppUsage) -> bool {
    usage.links.iter().any(|l| l.flows > 0)
}

fn scroll_page(id: &'static str) -> Stateful<Div> {
    div().id(id).size_full().overflow_y_scroll().p_5().flex().flex_col().gap_4()
}

fn tile(label: &'static str, value: String) -> Div {
    card().flex_1().gap_1().child(muted(label)).child(div().text_xl().child(value))
}

fn setting(label: &'static str, help: &'static str) -> Div {
    div().flex_1().min_w_0().flex().flex_col().gap_1().child(div().text_sm().child(label)).child(muted(help))
}

impl NetPick {
    fn values(&self, key: &str, pick: impl Fn(&Rate) -> f32) -> Vec<f32> {
        self.monitor.history.get(key).map(|h| h.iter().map(pick).collect()).unwrap_or_default()
    }

    fn hover_on(&self, id: &str) -> Option<f32> {
        self.hover.as_ref().filter(|(chart, _)| chart == id).map(|(_, at)| *at)
    }

    fn live_chart(
        &self,
        id: SharedString,
        series: Vec<Series>,
        height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.entity().downgrade();
        chart(id.clone(), series, self.range, height, self.hover_on(&id), move |at, _, cx| {
            let _ = view.update(cx, |this, cx| {
                let next = at.map(|at| (id.clone(), at));
                if this.hover != next {
                    this.hover = next;
                    cx.notify();
                }
            });
        })
    }

    /// Moment the legends show: the one under the cursor, or else now.
    fn moment(&self, id: &str) -> String {
        match self.hover_on(id) {
            Some(at) => (texts().seconds_ago)(((1. - at) * (self.range - 1) as f32).round() as u32),
            None => texts().now.into(),
        }
    }

    fn range_picker(&self, cx: &mut Context<Self>) -> Div {
        div().flex().gap_1().children(RANGES.map(|(range, label)| {
            chip(label, label, None, self.range == range).on_click(cx.listener(move |this, _, _, cx| {
                this.range = range;
                cx.notify();
            }))
        }))
    }

    /// Networks an app is using right now.
    fn live_links(&self, usage: &AppUsage) -> Div {
        div().flex().flex_wrap().gap_3().children(usage.links.iter().filter(|l| l.flows > 0).map(|l| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_xs()
                .child(dot(self.iface_color(&l.iface)))
                .child(self.iface_label(&l.iface))
        }))
    }

    // --- Overview -----------------------------------------------------------

    pub(super) fn overview(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        const CHART: &str = "all-ifaces";
        let t = texts();
        let ifaces: Vec<_> = self.monitor.host.ifaces.iter().filter(|i| i.online).collect();
        // A VPN's traffic goes out through a physical interface: adding it to the
        // total would count it twice.
        let total = ifaces.iter().filter(|i| i.kind != Kind::Vpn).fold(Rate::default(), |sum, i| {
            let rate = self.monitor.rate(&i.key);
            Rate { rx: sum.rx + rate.rx, tx: sum.tx + rate.tx }
        });
        let hover = self.hover_on(CHART);
        let mut series = Vec::new();
        let mut legend = Vec::new();
        for iface in &ifaces {
            let values = self.values(&iface.key, |r| r.rx + r.tx);
            legend.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .child(dot(self.iface_color(&iface.key)))
                    .child(iface.label.clone())
                    .child(muted(rate(value_at(&values, self.range, hover).into()))),
            );
            series.push(Series { color: self.iface_color(&iface.key), values });
        }

        let mut active: Vec<_> = self.monitor.usage.values().filter(|u| is_active(u)).collect();
        active.sort_by(|a, b| total_rate(b).total_cmp(&total_rate(a)).then_with(|| a.name.cmp(&b.name)));

        scroll_page("overview")
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(tile(t.total_received, rate(total.rx.into())))
                    .child(tile(t.total_sent, rate(total.tx.into())))
                    .child(tile(t.active_interfaces, ifaces.len().to_string()))
                    .child(tile(t.connected_apps, active.len().to_string())),
            )
            .child(
                card()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(title(t.speed_by_interface))
                            .child(self.range_picker(cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_4()
                            .children(legend)
                            .child(muted(self.moment(CHART))),
                    )
                    .child(self.live_chart(CHART.into(), series, 220., cx)),
            )
            .child(
                card()
                    .child(title(t.who_uses_what))
                    .when(active.is_empty(), |d| d.child(muted(t.no_connections)))
                    .children(active.into_iter().map(|usage| {
                        let (rx, tx) = usage.links.iter().fold((0., 0.), |s, l| (s.0 + l.rx_rate, s.1 + l.tx_rate));
                        let id = usage.id.clone();
                        div()
                            .id(SharedString::from(usage.id.clone()))
                            .flex()
                            .items_center()
                            .gap_3()
                            .py_1()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(RAISED)))
                            .child(div().w(px(200.)).truncate().text_sm().child(usage.name.clone()))
                            .child(self.live_links(usage).flex_1())
                            .child(muted(format!("↓ {}", rate(rx))).w(px(100.)))
                            .child(muted(format!("↑ {}", rate(tx))).w(px(100.)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected = Some(id.clone());
                                this.page = super::Page::Apps;
                                cx.notify();
                            }))
                    }))
                    .when(self.phase != crate::controller::Phase::Running, |d| d.child(muted(t.speed_needs_rules))),
            )
    }

    // --- Interfaces ---------------------------------------------------------

    pub(super) fn interfaces(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut known: Vec<_> = self.config.known.iter().collect();
        known.sort_by_key(|k| (!self.is_online(&k.key), k.kind));
        let cards: Vec<_> = known
            .into_iter()
            // A macOS VPN changes name on every connection: don't pile up the old ones.
            .filter(|k| self.is_online(&k.key) || k.kind != Kind::Vpn)
            .map(|k| self.interface_card(&k.key, cx))
            .collect();
        scroll_page("interfaces")
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(title(texts().interfaces))
                    .child(self.range_picker(cx)),
            )
            .children(cards)
    }

    fn interface_card(&self, key: &str, cx: &mut Context<Self>) -> Div {
        let t = texts();
        let kind = self.config.known.iter().find(|k| k.key == key).map_or(Kind::Other, |k| k.kind);
        let live = self.monitor.host.ifaces.iter().find(|i| i.key == key && i.online);
        let is_default = self.monitor.host.system_default.as_deref() == Some(key);
        let header = div()
            .flex()
            .items_center()
            .gap_3()
            .child(title(self.iface_label(key)))
            .child(muted(kind.label()))
            .when(is_default, |d| d.child(muted(format!("· {}", t.system_default))));
        let Some(live) = live else { return card().child(header.child(muted(format!("· {}", t.unavailable)))) };

        let hover = self.hover_on(key);
        let (rx, tx) = (self.values(key, |r| r.rx), self.values(key, |r| r.tx));
        let entry = |label: &str, color, values: &[f32]| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_sm()
                .child(dot(color))
                .child(label.to_owned())
                .child(muted(rate(value_at(values, self.range, hover).into())))
        };
        let users: Vec<_> = self
            .monitor
            .usage
            .values()
            .filter(|u| u.links.iter().any(|l| l.iface == key && l.flows > 0))
            .map(|u| u.name.clone())
            .collect();
        let addresses: Vec<_> = live.ipv4.iter().map(ToString::to_string).collect();
        card()
            .child(header.child(muted(addresses.join(", "))))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(entry(t.received, series(0), &rx))
                    .child(entry(t.sent, series(1), &tx))
                    .child(muted(self.moment(key))),
            )
            .child(self.live_chart(
                key.to_owned().into(),
                vec![Series { color: series(0), values: rx }, Series { color: series(1), values: tx }],
                130.,
                cx,
            ))
            .child(muted(if users.is_empty() {
                t.no_connected_apps.to_string()
            } else {
                (t.used_by)(&users.join(", "))
            }))
    }

    // --- Applications -------------------------------------------------------

    fn rows(&self) -> Vec<Row> {
        let mut names: BTreeMap<&str, &str> = BTreeMap::new();
        names.extend(self.installed.iter().map(|(id, n)| (id.as_str(), n.as_str())));
        names.extend(self.config.rules.iter().map(|(id, r)| (id.as_str(), r.name.as_str())));
        names.extend(self.monitor.usage.iter().map(|(id, u)| (id.as_str(), u.name.as_str())));
        let search = self.search.to_lowercase();
        let mut rows: Vec<_> = names
            .into_iter()
            // "?" gathers the connections whose process wasn't found.
            .filter(|(id, name)| *id != "?" && name.to_lowercase().contains(&search))
            .map(|(id, name)| {
                let usage = self.monitor.usage.get(id);
                Row {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    rate: usage.map_or(0., total_rate),
                    active: usage.is_some_and(is_active),
                    ruled: self.config.rules.contains_key(id),
                }
            })
            .collect();
        // Not sorted by speed: the list would move under the pointer.
        rows.sort_by_cached_key(|r| (Reverse(r.ruled), Reverse(r.active), r.name.to_lowercase()));
        rows
    }

    fn summary(&self, id: &str) -> String {
        match self.config.rules.get(id) {
            None => texts().default.into(),
            Some(rule) if rule.blocked => texts().network_blocked.into(),
            Some(rule) => {
                let names: Vec<_> = rule.interfaces.iter().map(|k| self.iface_label(k)).collect();
                let names = names.join(" + ");
                if rule.kill_switch { (texts().with_kill_switch)(&names) } else { names }
            }
        }
    }

    pub(super) fn apps_page(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = texts();
        let rows = self.rows();
        let count = rows.len();
        let placeholder = self.search.is_empty();
        let search = div()
            .id("search")
            .track_focus(&self.search_focus)
            .flex_1()
            .min_w_0()
            .px_3()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(LINE))
            .focus(|s| s.border_color(rgb(0x338ced)))
            .bg(rgb(BG))
            .text_sm()
            .cursor_text()
            .when(placeholder, |d| d.text_color(rgb(MUTED)).child(t.search))
            .when(!placeholder, |d| d.child(self.search.clone()))
            .on_click(cx.listener(|this, _, window, cx| this.search_focus.focus(window, cx)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let key = &event.keystroke;
                match key.key.as_str() {
                    "backspace" => {
                        this.search.pop();
                    }
                    "escape" => this.search.clear(),
                    _ => match &key.key_char {
                        Some(text) if !text.chars().any(char::is_control) => this.search.push_str(text),
                        _ => return,
                    },
                }
                cx.notify();
            }));
        let add = button("add", t.add, RAISED).on_click(cx.listener(|_, _, _, cx| {
            let picked = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(texts().choose.into()),
            });
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(Some(paths))) = picked.await
                    && let Some(path) = paths.first()
                {
                    let app = apps::from_path(path);
                    let _ = this.update(cx, |this, cx| {
                        this.add_app(app);
                        cx.notify();
                    });
                }
            })
            .detach();
        }));
        let list = uniform_list(
            "apps",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                rows[range].iter().map(|row| this.app_row(row, cx)).collect::<Vec<_>>()
            }),
        )
        .flex_1()
        .min_h_0();
        div()
            .flex()
            .size_full()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w(px(330.))
                    .h_full()
                    .gap_2()
                    .p_3()
                    .border_r_1()
                    .border_color(rgb(LINE))
                    .child(div().flex().gap_2().child(search).child(add))
                    .child(list),
            )
            .child(div().flex_1().min_w_0().h_full().child(match &self.selected {
                Some(id) => self.rule_editor(id, cx).into_any_element(),
                None => div().p_5().child(muted(t.select_an_app)).into_any_element(),
            }))
    }

    fn app_row(&self, row: &Row, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = row.id.clone();
        let selected = self.selected.as_ref() == Some(&row.id);
        div()
            .id(SharedString::from(row.id.clone()))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .w_full()
            .h(px(48.))
            .px_3()
            .rounded_md()
            .cursor_pointer()
            .when(selected, |d| d.bg(rgb(RAISED)))
            .hover(|s| s.bg(rgb(RAISED)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().truncate().child(row.name.clone()))
                    .child(muted(self.summary(&row.id)).truncate()),
            )
            .when(row.active, |d| {
                let text = if row.rate > 0. { rate(row.rate) } else { texts().connected.into() };
                d.child(muted(text).flex_none())
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(id.clone());
                cx.notify();
            }))
    }

    /// Interfaces on offer: those known, then the generic VPN. Old VPN names only
    /// stay if `keep` still uses them.
    fn choices(&self, keep: &[IfaceKey]) -> Vec<IfaceKey> {
        let known = self.config.known.iter().filter(|k| k.kind != Kind::Vpn || self.is_online(&k.key));
        let mut keys: Vec<_> = known.map(|k| k.key.clone()).collect();
        keys.push(ANY_VPN.into());
        for key in keep {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
        keys
    }

    fn iface_chip(&self, group: &str, key: &str, on: bool) -> Stateful<Div> {
        let label = self.iface_label(key);
        let label = if self.is_online(key) { label } else { format!("{label} ({})", texts().unavailable) };
        chip(SharedString::from(format!("{group}:{key}")), label, Some(self.iface_color(key)), on)
    }

    fn rule_editor(&self, id: &str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = texts();
        let rule = self.config.rules.get(id).cloned().unwrap_or_default();
        let automatic = rule.is_default();
        let usage = self.monitor.usage.get(id);

        let mut networks = div().flex().flex_wrap().gap_2().child(
            chip("net-default", t.default, None, automatic).on_click(cx.listener(|this, _, _, cx| {
                this.edit_rule(cx, |r| {
                    r.blocked = false;
                    r.interfaces.clear();
                })
            })),
        );
        for key in self.choices(&rule.interfaces) {
            let on = !rule.blocked && rule.interfaces.contains(&key);
            networks = networks.child(self.iface_chip("net", &key, on).on_click(cx.listener(move |this, _, _, cx| {
                let key = key.clone();
                this.edit_rule(cx, |r| {
                    r.blocked = false;
                    match r.interfaces.iter().position(|k| *k == key) {
                        Some(at) => {
                            r.interfaces.remove(at);
                        }
                        None => r.interfaces.push(key),
                    }
                })
            })));
        }
        networks =
            networks.child(chip("net-block", t.block, None, rule.blocked).on_click(cx.listener(|this, _, _, cx| {
                this.edit_rule(cx, |r| {
                    r.blocked = true;
                    r.interfaces.clear();
                })
            })));

        let spread = (rule.interfaces.len() > 1).then(|| {
            let options = [
                (Spread::PerServer, t.by_server, t.by_server_help),
                (Spread::PerConnection, t.by_connection, t.by_connection_help),
                (Spread::Priority, t.by_priority, t.by_priority_help),
            ];
            let help = options.iter().find(|o| o.0 == rule.spread).map_or("", |o| o.2);
            card()
                .child(title(t.sharing))
                .child(div().flex().flex_wrap().gap_2().children(options.map(|(value, label, _)| {
                    chip(label, label, None, rule.spread == value)
                        .on_click(cx.listener(move |this, _, _, cx| this.edit_rule(cx, |r| r.spread = value)))
                })))
                .child(muted(help))
        });

        let safety = (!rule.interfaces.is_empty()).then(|| {
            let mut fallback = div().flex().flex_wrap().gap_2().child(
                chip("fb-none", t.none, None, rule.fallback.is_none())
                    .on_click(cx.listener(|this, _, _, cx| this.edit_rule(cx, |r| r.fallback = None))),
            );
            let keep: Vec<_> = rule.fallback.iter().cloned().collect();
            for key in self.choices(&keep).into_iter().filter(|k| !rule.interfaces.contains(k)) {
                let on = rule.fallback.as_ref() == Some(&key);
                fallback =
                    fallback.child(self.iface_chip("fb", &key, on).on_click(cx.listener(move |this, _, _, cx| {
                        let key = key.clone();
                        this.edit_rule(cx, |r| r.fallback = Some(key))
                    })));
            }
            card()
                .child(title(if rule.interfaces.len() > 1 { t.if_these_unavailable } else { t.if_this_unavailable }))
                .child(muted(t.fallback_interface))
                .child(fallback)
                .child(
                    div().flex().items_center().gap_3().child(setting(t.kill_switch, t.kill_switch_help)).child(
                        toggle("kill", rule.kill_switch)
                            .on_click(cx.listener(|this, _, _, cx| this.edit_rule(cx, |r| r.kill_switch ^= true))),
                    ),
                )
        });

        let activity = usage.map(|usage| {
            card()
                .child(title(t.activity))
                .children(usage.links.iter().map(|l| {
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(dot(self.iface_color(&l.iface)))
                        .child(div().flex_1().min_w_0().truncate().text_sm().child(self.iface_label(&l.iface)))
                        .child(muted((t.connections)(l.flows)).w(px(90.)))
                        .child(muted(format!("↓ {} ({})", rate(l.rx_rate), bytes(l.rx as f64))).w(px(150.)))
                        .child(muted(format!("↑ {} ({})", rate(l.tx_rate), bytes(l.tx as f64))).w(px(150.)))
                }))
                .when(usage.blocked > 0, |d| d.child(muted(format!("✕ {}", (t.blocked_connections)(usage.blocked)))))
        });

        scroll_page("rule")
            .child(div().text_xl().child(self.app_name(id)))
            .child(muted(id.to_owned()))
            .child(card().child(title(t.network)).child(muted(t.choose_interfaces)).child(networks))
            .children(spread)
            .children(safety)
            .children(activity)
    }

    // --- Settings -----------------------------------------------------------

    fn default_picker(
        &self,
        group: &'static str,
        none: &'static str,
        current: Option<&IfaceKey>,
        set: fn(&mut Config, Option<IfaceKey>),
        cx: &mut Context<Self>,
    ) -> Div {
        let keep: Vec<_> = current.into_iter().cloned().collect();
        let mut row = div().flex().flex_wrap().gap_2().child(
            chip(group, none, None, current.is_none())
                .on_click(cx.listener(move |this, _, _, cx| this.edit(cx, |c| set(c, None)))),
        );
        for key in self.choices(&keep) {
            row = row.child(self.iface_chip(group, &key, current == Some(&key)).on_click(cx.listener(
                move |this, _, _, cx| {
                    let key = key.clone();
                    this.edit(cx, |c| set(c, Some(key)))
                },
            )));
        }
        row
    }

    pub(super) fn settings(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = texts();
        let config = &self.config;
        scroll_page("settings")
            .child(card().child(title(t.default_interface)).child(muted(t.default_interface_help)).child(
                self.default_picker(
                    "default",
                    t.chosen_by_system,
                    config.default_iface.as_ref(),
                    |c, key| c.default_iface = key,
                    cx,
                ),
            ))
            .child(
                card()
                    .child(title(t.if_this_unavailable))
                    .child(muted(t.fallback_interface))
                    .child(self.default_picker(
                        "default-fb",
                        t.none,
                        config.default_fallback.as_ref(),
                        |c, key| c.default_fallback = key,
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(setting(t.general_kill_switch, t.general_kill_switch_help))
                            .child(toggle("default-kill", config.default_kill_switch).on_click(
                                cx.listener(|this, _, _, cx| this.edit(cx, |c| c.default_kill_switch ^= true)),
                            )),
                    ),
            )
            .child(
                card().child(
                    div().flex().items_center().gap_3().child(setting(t.keep_rules, t.keep_rules_help)).child(
                        toggle("keep", config.keep_engine)
                            .on_click(cx.listener(|this, _, _, cx| this.edit(cx, |c| c.keep_engine ^= true))),
                    ),
                ),
            )
            .child(muted(t.local_network_note))
            .child(muted(t.dns_note))
    }
}
