//! One codebase, every target:
//!   prism run web | macos | ios | tvos | watchos | android, or `cargo run` on Linux
//!
//! The app lives in this library: `main.rs` calls [`run`], and Android loads
//! it as a shared library (`prism::android_main!`).
//!
//! Four tabs, each with its own navigation stack:
//! - Todos:      `/` and `/todos/:id`, a shared `Store` entity, plus a widget.
//! - Focus:      a timer as a Live Activity (lock screen + Dynamic Island),
//!   and a notification when it ends.
//! - Components: the `prism::ui` gallery, custom vs native controls.
//! - Settings:   live theming (system/light/dark, accent, shape, native controls)
//!   and language (English, French, Arabic right-to-left).

mod about;
mod background;
mod car;
mod decor;
mod departures;
mod device;
mod focus;
mod forms;
mod interact;
mod islands;
mod layout;
mod media;
mod menus;
mod purchases;
mod push;
mod report;
mod scene;
mod security;
mod strings;
mod timetable;
mod typography;
mod vectors;
mod widgets;

use prism::prelude::*;
use prism::ui::{self, Theme};
use prism::{Alert, Menu, MenuItem};

prism::android_main!(run);

/// The web page's head: icon, theme color, home-screen metas (nothing natively).
trait WebHead {
    fn web_head(self) -> Self;
}

impl WebHead for Application {
    #[cfg(feature = "web")]
    fn web_head(self) -> Self {
        self.web(|w| {
            w.favicon("prism.png")
                .apple_touch_icon("prism.png")
                .theme_color("#5856d6")
                .meta("apple-mobile-web-app-title", "Prism")
                // The standard name; older iOS Safari reads Apple's.
                .meta("mobile-web-app-capable", "yes")
                .meta("apple-mobile-web-app-capable", "yes")
                .meta(
                    "description",
                    "Prism: one Rust UI for the web and native platforms",
                )
        })
    }

    #[cfg(not(feature = "web"))]
    fn web_head(self) -> Self {
        self
    }
}

/// Starts the app (every platform).
pub fn run() {
    let app = Application::new()
        .title("Prism")
        .size(460., 720.)
        // Desktop: the tabs and the counter's row stay whole (#352).
        .min_size(360., 480.)
        .assets(concat!(env!("CARGO_MANIFEST_DIR"), "/assets"))
        .window_chrome(window_chrome())
        .web_head();
    // Debug builds sell through Products.storekit (purchases.rs).
    #[cfg(debug_assertions)]
    let app = app.store(purchases::test_store());
    app.run(|cx| {
        strings::install(cx);
        background::install(cx);
        push::install(cx);
        let theme = load_theme(cx);
        ui::set_theme(cx, theme);
        let store = cx.new_entity(|cx| Store::load(cx));
        widgets::register(cx, store);
        departures::register(cx);
        car::register(cx, store);
        menus::install(cx, store);
        let focus = focus::install(cx, store);
        Router::new()
            // Titles follow the language (recomputed on every render).
            // Tabs render on their first selection; `.eager()` after a
            // tab renders it up front.
            .tab_with(strings::tabs_todos, "checklist", "/")
            .tab_with(strings::tabs_focus, "timer", "/focus")
            .tab_with(strings::tabs_components, "square.grid.2x2", "/components")
            .tab_with(strings::tabs_settings, "gearshape", "/settings")
            .route("/", move |cx, _| cx.new_entity(|cx| Home::new(store, cx)))
            .route("/todos/new", move |cx, _| {
                cx.new_entity(|_| NewTodo {
                    store,
                    title: String::new(),
                })
            })
            .route("/todos/:id", move |cx, p| {
                let id = p.parse("id").unwrap_or(0);
                cx.new_entity(|cx| TodoDetail::new(store, id, cx))
            })
            .route("/components", |cx, _| cx.new_entity(Gallery::new))
            .route("/settings", |cx, _| {
                cx.new_entity(|cx| Settings {
                    security: cx.new(security::SecurityDemo::new),
                    pro: cx.new(purchases::ProCard::new),
                })
            })
            .route("/focus", move |_, _| focus)
            .route("/components/list", |cx, _| cx.new_entity(LongList::new))
            .route("/components/table", |cx, _| {
                cx.new_entity(|_| timetable::TimetableScreen)
            })
            .route("/components/media", |cx, _| {
                cx.new_entity(media::MediaDemo::new)
            })
            .route("/components/svg", |cx, _| {
                cx.new_entity(|_| vectors::VectorsScreen)
            })
            .route("/components/islands", |cx, _| {
                cx.new_entity(islands::IslandsDemo::new)
            })
            .route("/push", |cx, _| cx.new_entity(|_| push::PushScreen))
            .route("/components/report", |cx, p| {
                cx.new_entity(|cx| report::Report::new(p, cx))
            })
            .build(cx)
    });
}

/// A screen with the theme's background and a scrollable body.
/// `PRISM_CHROME=custom`: the window has no title bar (macOS, Windows).
/// On Windows the menu bar's row takes its place: the caption buttons sit
/// at its end and its empty part moves the window. On macOS the tab bar
/// along the top edge does, keeping room for the traffic lights.
fn window_chrome() -> WindowChrome {
    match std::env::var("PRISM_CHROME").as_deref() {
        Ok("custom") => WindowChrome::Custom {
            traffic_lights: None,
        },
        _ => WindowChrome::Standard,
    }
}

/// The app's own title bar, with custom window chrome, when the window's
/// buttons are over the app's views (`window_controls()`: `None` while the
/// menu bar, the tab bar or a header holds them, as in this app with its
/// tabs): it moves the window and keeps room for the buttons (at the left
/// on macOS, the right on Windows); its button keeps its clicks.
fn custom_title_bar(cx: &mut Context<Home>) -> Option<prism::Div> {
    let controls = cx.window_controls()?;
    let (left, right) = controls.insets(cx.window_size().0);
    Some(
        div()
            .h(px(controls.bottom().max(40.)))
            .pl(left + 12.)
            .pr(right + 12.)
            .flex_row()
            .items_center()
            .gap(8.)
            .window_drag()
            .child(text("Prism").semibold().flex_1())
            .child(
                ui::button(strings::todos_new(cx))
                    .small()
                    .ghost()
                    .on_click(cx.listener(|_, _, cx| cx.present("/todos/new"))),
            ),
    )
}

fn page(title: impl Into<String>, cx: &App) -> (prism::Screen, prism::Scroll) {
    let t = Theme::of(cx);
    (
        screen(title).bg(t.background),
        // Watches: every point counts.
        scroll()
            .p(20.)
            .gap(20.)
            .on_device(DeviceKind::Watch, |s| s.p(6.).gap(10.)),
    )
}

// --- Shared state ---------------------------------------------------------------------

#[derive(Clone)]
pub(crate) struct Todo {
    pub id: u64,
    pub title: String,
    pub done: bool,
}

/// App data, shared by every screen. Not a view: it never renders.
pub(crate) struct Store {
    pub todos: Vec<Todo>,
    next_id: u64,
}

impl Store {
    /// Loads saved todos (one per line: `id<TAB>done<TAB>title`).
    fn load(cx: &mut App) -> Self {
        let todos: Vec<Todo> = match cx.storage().get("todos") {
            Some(saved) => saved
                .lines()
                .filter_map(|line| {
                    let mut parts = line.splitn(3, '\t');
                    Some(Todo {
                        id: parts.next()?.parse().ok()?,
                        done: parts.next()? == "1",
                        title: parts.next()?.to_string(),
                    })
                })
                .collect(),
            None => vec![Todo {
                id: 1,
                // A first todo, in the app's language (then kept as typed).
                title: strings::todos_sample(cx),
                done: true,
            }],
        };
        let next_id = todos.iter().map(|t| t.id).max().unwrap_or(0) + 1;
        Store { todos, next_id }
    }

    /// Persists and re-renders everything that observes the store.
    fn save(&self, cx: &mut Context<Self>) {
        let data: Vec<String> = self
            .todos
            .iter()
            .map(|t| {
                let title = t.title.replace(['\t', '\n'], " ");
                format!("{}\t{}\t{title}", t.id, if t.done { 1 } else { 0 })
            })
            .collect();
        cx.storage().set("todos", &data.join("\n"));
        cx.notify();
    }

    fn get(&self, id: u64) -> Option<&Todo> {
        self.todos.iter().find(|t| t.id == id)
    }

    pub fn open(&self) -> usize {
        self.todos.iter().filter(|t| !t.done).count()
    }

    pub fn add(&mut self, title: String, cx: &mut Context<Self>) {
        self.todos.push(Todo {
            id: self.next_id,
            title,
            done: false,
        });
        self.next_id += 1;
        self.save(cx);
    }

    pub fn toggle(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.todos.iter_mut().find(|t| t.id == id) {
            t.done = !t.done;
            self.save(cx);
        }
    }

    pub fn delete(&mut self, id: u64, cx: &mut Context<Self>) {
        self.todos.retain(|t| t.id != id);
        self.save(cx);
    }
}

// --- Tab 1: todos -----------------------------------------------------------------------

struct Home {
    refreshing: bool,
    synced: u32,
    counter: Entity<CounterCard>,
    todos: Entity<TodoList>,
    store: Entity<Store>,
}

impl Home {
    fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_: &mut Home, _, _| {});
        Home {
            refreshing: false,
            synced: 0,
            counter: cx.new(|_| CounterCard::default()),
            todos: cx.new(|cx| {
                cx.observe(&store, |_: &mut TodoList, _, _| {});
                TodoList {
                    store,
                    draft: String::new(),
                }
            }),
            store,
        }
    }
}

impl Render for Home {
    fn render(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        let open = self.store.read(cx).open();
        let (screen, body) = page("Prism", cx);
        let mut info = format!(
            "{} · {}",
            strings::home_info(cx, prism::BACKEND),
            strings::home_open(cx, open as i64)
        );
        if self.synced > 0 {
            info = format!("{info} · {}", strings::home_synced(cx, self.synced));
        }
        let today = cx.format_date(strings::now(), DateStyle::Long);
        let title_bar = custom_title_bar(cx);
        screen
            // A "+" in the navigation bar opens the new todo sheet (#30).
            .trailing(
                prism::bar_button(strings::todos_new(cx))
                    .icon("plus")
                    .on_click(std::rc::Rc::new(|_: &ClickEvent, app: &mut App| {
                        app.present("/todos/new")
                    })),
            )
            .child(
                body
                    // Pull down to "sync" (a fake one-second task).
                    .refreshing(self.refreshing)
                    .on_refresh(cx.listener(|this, _, cx| {
                        this.refreshing = true;
                        cx.spawn(async move |this, cx| {
                            cx.sleep(std::time::Duration::from_secs(1)).await;
                            cx.update_entity(&this, |h, _| {
                                h.refreshing = false;
                                h.synced += 1;
                            });
                        });
                    }))
                    .when_some(title_bar, |b, bar| b.child(bar))
                    .child(text(info).text_size(14.).text_color(t.muted))
                    .child(
                        text(background::summary(cx))
                            .text_size(14.)
                            .text_color(t.muted),
                    )
                    .child(
                        text(strings::home_today(cx, &today))
                            .text_size(14.)
                            .text_color(t.muted),
                    )
                    // Laptops and up: the counter beside the todo list.
                    .child(
                        div()
                            .gap(20.)
                            .lg(|s| s.flex_row().items_start())
                            .child(div().lg(|s| s.w(px(340.))).child(self.counter))
                            .child(div().lg(|s| s.flex_1()).child(self.todos)),
                    ),
            )
    }
}

#[derive(Default)]
struct CounterCard {
    count: i32,
}

impl Render for CounterCard {
    fn render(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        // 0…10 fills the bar; it slides to its new width (skipped with Reduce Motion).
        let fill = (self.count.clamp(0, 10) as f32) / 10.;
        let bar = div()
            .h(px(6.))
            .rounded(3.)
            .bg(t.border)
            .flex_row()
            .child(
                div()
                    .h(px(6.))
                    .w(relative(fill))
                    .rounded(3.)
                    .bg(t.accent)
                    .transition(Transition::spring(350)),
            )
            .accessibility_hidden();
        ui::card().child(bar).child(
            div()
                .flex_row()
                .items_center()
                .justify_between()
                // On a watch the number sits above the buttons.
                .on_device(DeviceKind::Watch, |s| s.flex_col().items_start().gap(6.))
                .child(
                    div()
                        .flex_row()
                        .items_center()
                        .gap(8.)
                        .child(
                            text(self.count.to_string())
                                .text_size(40.)
                                .on_device(DeviceKind::Watch, |s| s.text_size(30.))
                                .bold()
                                .text_color(t.accent)
                                .accessibility_label(strings::counter_label(cx, self.count))
                                .min_w(px(64.)),
                        )
                        // Ten and up: a star pops in and keeps pulsing.
                        .when(self.count >= 10, |row| {
                            row.child(
                                image("star.fill")
                                    .text_size(24.)
                                    .text_color(t.accent)
                                    .enter(Pose::pop())
                                    .exit(Pose::pop())
                                    .repeat(Pose::new().scale(1.25), Transition::ease(700))
                                    .accessibility_hidden(),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_row()
                        .gap(8.)
                        .child(
                            ui::button("−1")
                                .secondary()
                                .hint(strings::counter_decrement_hint(cx))
                                .on_click(cx.listener(|this, _, _| this.count -= 1)),
                        )
                        .child(
                            ui::button("+1").on_click(cx.listener(|this, _, _| this.count += 1)),
                        ),
                ),
        )
    }
}

struct TodoList {
    store: Entity<Store>,
    draft: String,
}

impl Render for TodoList {
    fn render(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        let store = self.store.read(cx);
        ui::card()
            .child(ui::heading(strings::todos_heading(cx)))
            .child(
                div()
                    .flex_row()
                    .flex_wrap()
                    .gap(8.)
                    .items_center()
                    .child(
                        text_input()
                            .flex_1()
                            .value(self.draft.clone())
                            .placeholder(strings::todos_placeholder(cx))
                            .accessibility_label(strings::screens_new_todo(cx))
                            .on_input(
                                cx.listener(|this, e: &InputEvent, _| this.draft = e.value.clone()),
                            ),
                    )
                    .child(
                        ui::button(strings::todos_new(cx))
                            .secondary()
                            .hint(strings::todos_new_hint(cx))
                            .on_click(std::rc::Rc::new(|_: &ClickEvent, app: &mut App| {
                                app.present("/todos/new")
                            })),
                    )
                    .child(ui::button(strings::todos_add(cx)).on_click(cx.listener(
                        |this, _, cx| {
                            let title = this.draft.trim().to_string();
                            if !title.is_empty() {
                                cx.with_animation(Transition::spring(400), |cx| {
                                    this.store.update(cx, |s, cx| s.add(title, cx))
                                });
                                this.draft.clear();
                                // Added: the keyboard goes away.
                                cx.dismiss_keyboard();
                            }
                        },
                    ))),
            )
            // Gestures differ: swipe on phones, press and hold on watches
            // and TVs (watchOS, Wear OS, tvOS, Android TV), right-click on
            // computers and the web.
            .child(
                text(match cx.device_info().kind {
                    _ if cx.platform() == Platform::Web => strings::todos_hint_desktop(cx),
                    // Watches, TVs, headsets (pinch and hold): press and hold.
                    DeviceKind::Watch | DeviceKind::Tv | DeviceKind::Headset => {
                        strings::todos_hint_hold(cx)
                    }
                    DeviceKind::Phone | DeviceKind::Tablet => strings::todos_hint_mobile(cx),
                    _ => strings::todos_hint_desktop(cx),
                })
                .text_size(13.)
                .text_color(t.muted),
            )
            .children(store.todos.iter().map(|todo| {
                let status = if todo.done {
                    strings::todo_done(cx)
                } else {
                    strings::todo_open(cx)
                };
                let (id, store_e, done) = (todo.id, self.store, todo.done);
                let row = ui::list_row(todo.title.clone())
                    .leading(if todo.done { "✓" } else { "○" })
                    .subtitle(status)
                    .on_click(navigate_to(format!("/todos/{}", todo.id)))
                    .on_swipe_left(std::rc::Rc::new(move |_: &ClickEvent, app: &mut App| {
                        confirm_delete(app, store_e, id)
                    }))
                    .context_menu(
                        Menu::new()
                            .item(
                                MenuItem::new(strings::menu_open(cx))
                                    .icon("arrow.up.forward.square")
                                    .on_select(navigate_to(format!("/todos/{id}"))),
                            )
                            .item(
                                MenuItem::new(if done {
                                    strings::todo_mark_open(cx)
                                } else {
                                    strings::todo_mark_done(cx)
                                })
                                .icon(if done { "circle" } else { "checkmark.circle" })
                                .on_select(std::rc::Rc::new(
                                    move |_: &ClickEvent, app: &mut App| {
                                        app.with_animation(Transition::ease(250), |app| {
                                            store_e.update(app, |s, cx| s.toggle(id, cx))
                                        })
                                    },
                                )),
                            )
                            .separator()
                            .item(
                                MenuItem::new(strings::menu_delete(cx))
                                    .icon("trash")
                                    .destructive()
                                    .on_select(std::rc::Rc::new(
                                        move |_: &ClickEvent, app: &mut App| {
                                            confirm_delete(app, store_e, id)
                                        },
                                    )),
                            ),
                    )
                    .style({
                        let border = t.border;
                        move |s| {
                            s.border_width = 1.;
                            s.border_color = Some(border);
                            s.corner_radius = 8.;
                            s.padding.left = 12.;
                            s.padding.right = 12.;
                        }
                    });
                // Keyed, so a removed todo is the one that leaves. New rows
                // rise in; removed ones slide away.
                div()
                    .key(format!("todo-{id}"))
                    .enter(Pose::slide(0., 12.))
                    .exit(Pose::slide(-40., 0.))
                    .child(row)
            }))
    }
}

struct TodoDetail {
    store: Entity<Store>,
    id: u64,
}

impl TodoDetail {
    fn new(store: Entity<Store>, id: u64, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_: &mut TodoDetail, _, _| {});
        TodoDetail { store, id }
    }
}

impl Render for TodoDetail {
    fn render(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.id;
        let t = Theme::of(cx);
        let Some(todo) = self.store.read(cx).get(id) else {
            let (screen, body) = page(strings::screens_not_found(cx), cx);
            return screen
                .child(body.child(text(strings::todo_missing(cx, id)).text_color(t.muted)));
        };
        let (screen, body) = page(todo.title.clone(), cx);
        // A detail screen keeps a small title in the bar (iOS) (#30).
        screen.large_title(false).child(
            body.child(
                ui::card()
                    .child(
                        text(strings::todo_number(cx, id))
                            .text_size(13.)
                            .text_color(t.muted),
                    )
                    .child(ui::heading(todo.title.clone()).level(1))
                    .child(
                        ui::badge(if todo.done {
                            strings::todo_done(cx)
                        } else {
                            strings::todo_open(cx)
                        })
                        .tone(if todo.done {
                            ui::Variant::Primary
                        } else {
                            ui::Variant::Secondary
                        }),
                    ),
            )
            .child(
                div()
                    .flex_row()
                    .gap(8.)
                    .child(
                        ui::button(if todo.done {
                            strings::todo_mark_open(cx)
                        } else {
                            strings::todo_mark_done(cx)
                        })
                        .on_click(cx.listener(move |this, _, cx| {
                            this.store.update(cx, |s, cx| s.toggle(id, cx))
                        })),
                    )
                    .child(ui::button(strings::todo_delete(cx)).danger().on_click(
                        cx.listener(move |this, _, cx| confirm_delete(cx, this.store, id)),
                    )),
            ),
        )
    }
}

// --- Tab 2: component gallery ---------------------------------------------------------------

struct Gallery {
    device: Entity<device::DeviceDemo>,
    decor: Entity<decor::Decor>,
    forms: Entity<forms::Forms>,
    typography: Entity<typography::Typography>,
    scene: Entity<scene::Scene>,
    interact: Entity<interact::Interact>,
    quote: Option<Result<String, String>>,
    loading: bool,
    wifi: bool,
    bluetooth: bool,
    terms: bool,
    email: String,
    taps: u32,
    /// The highlighted bar of the orders chart.
    day: Option<usize>,
    /// The hour read out on the temperature chart.
    hour: Option<usize>,
}

impl Gallery {
    fn new(cx: &mut Context<Self>) -> Self {
        Gallery {
            device: cx.new(|_| device::DeviceDemo::default()),
            decor: cx.new(|_| decor::Decor::default()),
            forms: cx.new(|_| forms::Forms::default()),
            typography: cx.new(|_| typography::Typography::default()),
            scene: cx.new(|_| scene::Scene::default()),
            interact: cx.new(|_| interact::Interact::default()),
            quote: None,
            loading: false,
            wifi: false,
            bluetooth: false,
            terms: false,
            email: String::new(),
            taps: 0,
            day: None,
            hour: None,
        }
    }

    /// A sensor chart: a comfort band, a gap while the sensor was offline,
    /// the min–max range, a dashed forecast, the day's average, and a
    /// read-out of the tapped hour; a spinning "updating" indicator.
    fn temperature(&self, cx: &mut Context<Self>) -> prism::Div {
        let t = Theme::of(cx);
        let nan = f64::NAN;
        let measured = [
            19.4, 19.8, 20.5, 21.2, nan, nan, 22.6, 23.4, 22.9, nan, nan, nan, nan,
        ];
        let forecast = [
            nan, nan, nan, nan, nan, nan, nan, nan, 22.9, 22.3, 21.6, 20.8, 20.1,
        ];
        let lows = measured.map(|v| v - 0.7);
        let highs = measured.map(|v| v + 0.9);
        let known: Vec<f64> = measured.iter().copied().filter(|v| v.is_finite()).collect();
        let average = known.iter().sum::<f64>() / known.len() as f64;
        let hours: Vec<String> = (6..19).map(|h| strings::charts_hour(cx, h)).collect();
        div()
            .gap(8.)
            .child(
                div()
                    .flex_row()
                    .items_center()
                    .gap(6.)
                    .child(
                        div()
                            .flex_1()
                            .child(ui::heading(strings::charts_temperature(cx)).level(3)),
                    )
                    // A full turn, starting over: a spinner.
                    .child(
                        image("arrow.clockwise")
                            .text_size(13.)
                            .text_color(t.muted)
                            .repeat_from_start(Pose::new().rotate(360.), Transition::linear(1200))
                            .accessibility_hidden(),
                    )
                    .child(
                        text(strings::charts_updating(cx))
                            .text_size(12.)
                            .text_color(t.muted),
                    ),
            )
            .child(
                text(strings::charts_tap_point(cx))
                    .text_size(13.)
                    .text_color(t.muted),
            )
            .child(
                ui::line_chart()
                    .title(strings::charts_temperature(cx))
                    .series(strings::charts_measured(cx), measured)
                    .min_max(lows, highs)
                    .series(strings::charts_forecast(cx), forecast)
                    .dashed()
                    .labels(hours)
                    .x_label_every(3)
                    .y_ticks([16., 20., 24.])
                    .unit("°")
                    .band_labeled(19., 23., t.success, strings::charts_comfort(cx))
                    .reference_line(average, strings::charts_average(cx))
                    .selected(self.hour)
                    .on_select(cx.listener(|this, e: &ChangeEvent, _| {
                        this.hour = (this.hour != Some(e.index())).then_some(e.index());
                    }))
                    .height(170.),
            )
    }

    /// Stat tiles, a line chart, tappable bars, a donut and rings.
    fn charts(&self, cx: &mut Context<Self>) -> ui::Card {
        let temperature = self.temperature(cx);
        let t = Theme::of(cx);
        let days: Vec<String> = strings::charts_days(cx)
            .split(',')
            .map(str::to_string)
            .collect();
        let orders = [12., 18., 9., 24., 21., 30., 16.];
        let caption = match self.day {
            Some(i) => strings::charts_selected(cx, &days[i], orders[i] as i64),
            None => strings::charts_tap_bar(cx),
        };
        let euros = |v: f64| format!("{} €", cx.format_number(v, 0));
        ui::card()
            .child(ui::heading(strings::charts_heading(cx)))
            .child(
                div()
                    .flex_row()
                    .flex_wrap()
                    .gap(10.)
                    .child(
                        ui::stat(strings::charts_revenue(cx), euros(12480.))
                            .delta("+12%", true)
                            .trend([8., 9.5, 9., 11., 10.5, 12., 12.5]),
                    )
                    .child(
                        ui::stat(strings::charts_visitors(cx), cx.format_number(3204., 0))
                            .delta("−4%", false)
                            .trend([40., 38., 41., 36., 35., 37., 33.]),
                    ),
            )
            .child(
                ui::line_chart()
                    .title(strings::charts_revenue(cx))
                    .series(
                        strings::charts_this_week(cx),
                        [1.2, 1.9, 1.6, 2.4, 2.1, 3.1, 2.8],
                    )
                    .series(
                        strings::charts_last_week(cx),
                        [1.0, 1.4, 1.5, 1.7, 1.9, 2.2, 2.0],
                    )
                    .labels(days.clone())
                    .smooth()
                    .area()
                    .points()
                    .unit(" k€")
                    .height(160.),
            )
            .child(temperature)
            .child(ui::heading(strings::charts_orders(cx)).level(3))
            .child(text(caption).text_size(13.).text_color(t.muted))
            .child(
                // Grouped bars, a target line, and a read-out of the tapped day.
                ui::bar_chart()
                    .labels(days.clone())
                    .series(strings::charts_this_week(cx), orders)
                    .series(
                        strings::charts_last_week(cx),
                        [10., 14., 12., 19., 17., 22., 18.],
                    )
                    .reference_line(20., strings::charts_target(cx))
                    .selected(self.day)
                    .height(150.)
                    .on_select(cx.listener(|this, e: &ChangeEvent, _| {
                        this.day = (this.day != Some(e.index())).then_some(e.index());
                    })),
            )
            .child(ui::heading(strings::charts_budget(cx)).level(3))
            .child(
                ui::pie_chart()
                    .slice(strings::charts_rent(cx), 900.)
                    .slice(strings::charts_food(cx), 420.)
                    .slice(strings::charts_leisure(cx), 240.)
                    .slice(strings::charts_transport(cx), 160.)
                    .donut(euros(1720.))
                    .size(140.),
            )
            .child(
                div()
                    .flex_row()
                    .flex_wrap()
                    .justify_center()
                    .gap(24.)
                    .child(
                        ui::ring(0.72)
                            .label("72%")
                            .caption(strings::charts_goal(cx)),
                    )
                    .child(
                        ui::ring(0.45)
                            .label("9/20")
                            .caption(strings::charts_done(cx))
                            .color(t.success),
                    ),
            )
    }
}

/// SVG markup as a server would send it: drawn as native vectors by `svg()`
/// (a rounded rectangle, a ring with an even-odd hole, an arc path, a
/// rotated, dashed stroke).
const BADGE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="64" viewBox="0 0 48 32">
  <rect x="1" y="1" width="46" height="30" rx="7" fill="#5B5BD6"/>
  <path d="M16 5a11 11 0 1 0 0.01 0Z M16 10a6 6 0 1 0 0.01 0Z" fill="#fff" fill-rule="evenodd"/>
  <path d="M30 22 A6 6 0 0 1 42 22" fill="none" stroke="#FFD34D" stroke-width="2.5" stroke-linecap="round"/>
  <g transform="rotate(-12 36 11)"><line x1="29" y1="11" x2="43" y2="11" stroke="#fff" stroke-width="1.5" stroke-dasharray="2 1.5"/></g>
</svg>"##;

impl Render for Gallery {
    fn render(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        let email_error = (!self.email.is_empty() && !self.email.contains('@'))
            .then(|| strings::gallery_email_error(cx));
        let (screen, body) = page(strings::screens_components(cx), cx);
        let charts = self.charts(cx);
        screen.child(
            body.child(self.decor)
            .child(self.forms)
            .child(report::card(cx))
            .child(timetable::card(cx))
            .child(self.typography)
            .child(self.scene)
            .child(self.interact)
            .child(charts)
            .child(layout::card(
                cx,
                self.taps,
                cx.listener(|this, _, _| this.taps += 1),
            ))
            .child(
                ui::card()
                    .child(ui::heading(strings::gallery_buttons(cx)))
                    .child(
                        div()
                            .flex_row()
                            .flex_wrap()
                            .gap(8.)
                            .child(
                                ui::button(strings::gallery_primary(cx))
                                    .on_click(cx.listener(|this, _, _| this.taps += 1)),
                            )
                            .child(
                                ui::button(strings::gallery_secondary(cx))
                                    .secondary()
                                    .on_click(cx.listener(|this, _, _| this.taps += 1)),
                            )
                            .child(
                                ui::button(strings::gallery_ghost(cx))
                                    .ghost()
                                    .on_click(cx.listener(|this, _, _| this.taps += 1)),
                            )
                            .child(
                                ui::button(strings::gallery_danger(cx))
                                    .danger()
                                    .on_click(cx.listener(|this, _, _| this.taps += 1)),
                            )
                            .child(ui::button(strings::gallery_disabled(cx)).disabled(true)),
                    )
                    .child(
                        div()
                            .flex_row()
                            .gap(8.)
                            .items_center()
                            .child(
                                ui::button(strings::gallery_native(cx))
                                    .native()
                                    .on_click(cx.listener(|this, _, _| this.taps += 1)),
                            )
                            .child(
                                ui::button(strings::gallery_square_large(cx))
                                    .large()
                                    .style(|s| s.corner_radius = 0.)
                                    .on_click(cx.listener(|this, _, _| this.taps += 1)),
                            ),
                    )
                    .child(text(strings::gallery_taps(cx, self.taps as i64)).text_color(t.muted)),
            )
            .child(
                ui::card()
                    .child(ui::heading(strings::gallery_switches(cx)))
                    .child(
                        ui::switch(strings::gallery_wifi(cx), self.wifi).on_change(
                            cx.listener(|this, e: &ChangeEvent, _| this.wifi = e.checked()),
                        ),
                    )
                    .child(ui::divider())
                    .child(
                        ui::switch(strings::gallery_bluetooth(cx), self.bluetooth)
                            .native()
                            .on_change(
                                cx.listener(|this, e: &ChangeEvent, _| {
                                    this.bluetooth = e.checked()
                                }),
                            ),
                    )
                    .child(ui::divider())
                    .child(ui::checkbox(strings::gallery_terms(cx), self.terms).on_change(
                        cx.listener(|this, e: &ChangeEvent, _| this.terms = e.checked()),
                    )),
            )
            .child(
                ui::card().child(ui::heading(strings::gallery_text_field(cx))).child(
                    ui::text_field(strings::gallery_email(cx), self.email.clone())
                        .placeholder(strings::gallery_email_placeholder(cx))
                        .helper(strings::gallery_email_helper(cx))
                        .error(email_error)
                        .on_input(
                            cx.listener(|this, e: &InputEvent, _| this.email = e.value.clone()),
                        ),
                ),
            )
            .child(
                ui::card()
                    .child(ui::heading(strings::gallery_images(cx)))
                    .child(
                        div()
                            .flex_row()
                            .gap(12.)
                            .child(
                                picture("https://images.unsplash.com/photo-1506905925346-21bda4d32df4?w=600&q=70")
                                    .alt(strings::gallery_river_alt(cx))
                                    .w(px(180.))
                                    .h(px(120.))
                                    .rounded(12.),
                            )
                            .child(picture("prism.png").alt(strings::gallery_logo_alt(cx)).fit().size(px(120.)).rounded(24.)),
                    )
                    // From memory: a QR code, PNG bytes, SVG markup.
                    .child(
                        div()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(12.)
                            .child(
                                ui::qr_code("https://example.com/pair/8F3K-22QZ")
                                    .size(120.)
                                    .alt(strings::gallery_qr_alt(cx)),
                            )
                            .child(
                                picture_data(include_bytes!("../assets/prism.png"), "image/png")
                                    .alt(strings::gallery_memory_alt(cx))
                                    .fit()
                                    .size(px(64.)),
                            )
                            .child(svg(BADGE_SVG).alt(strings::gallery_svg_alt(cx)).w(px(96.))),
                    )
                    .child(
                        ui::list_row(strings::gallery_list(cx, cx.format_number(10_000., 0)))
                            .subtitle(strings::gallery_list_subtitle(cx))
                            .leading("☰")
                            .on_click(navigate_to("/components/list")),
                    )
                    .child(
                        ui::list_row(strings::gallery_islands(cx))
                            .subtitle(strings::gallery_islands_subtitle(cx))
                            .leading("◇")
                            .on_click(navigate_to("/components/islands")),
                    )
                    .child(
                        ui::list_row(strings::gallery_media(cx))
                            .subtitle(strings::gallery_media_subtitle(cx))
                            .leading("▶")
                            .on_click(navigate_to("/components/media")),
                    )
                    .child(
                        ui::list_row(strings::gallery_vectors(cx))
                            .subtitle(strings::gallery_vectors_subtitle(cx))
                            .leading("◈")
                            .on_click(navigate_to("/components/svg")),
                    ),
            )
            .child(
                ui::card()
                    .child(ui::heading(strings::gallery_network(cx)))
                    .child(match (&self.quote, self.loading) {
                        (_, true) => text(strings::gallery_loading(cx)).text_color(t.muted).into_element(),
                        (Some(Ok(q)), _) => text(format!("“{q}”")).into_element(),
                        (Some(Err(e)), _) => text(strings::gallery_failed(cx, e))
                            .text_color(t.danger)
                            .into_element(),
                        (None, _) => text(strings::gallery_fetch_intro(cx))
                            .text_color(t.muted)
                            .into_element(),
                    })
                    .child(
                        ui::button(strings::gallery_fetch(cx))
                            .secondary()
                            .disabled(self.loading)
                            .on_click(cx.listener(|this, _, cx| {
                                this.loading = true;
                                cx.spawn(async move |this, cx| {
                                    use prism::http::{Fetch, Request};
                                    let res = cx
                                        .fetch(
                                            Request::get("https://api.github.com/zen")
                                                .header("user-agent", "prism-example"),
                                        )
                                        .await;
                                    cx.update_entity(&this, |g, _| {
                                        g.loading = false;
                                        g.quote = Some(match res {
                                            Ok(r) if r.ok() => Ok(r.text()),
                                            Ok(r) => Err(format!("HTTP {}", r.status)),
                                            Err(e) => Err(e.to_string()),
                                        });
                                    });
                                })
                                // Completes even if the user leaves the app meanwhile.
                                .finish_in_background();
                            })),
                    ),
            )
            .child(about::card(cx))
            .child(self.device)
            .child(
                ui::card()
                    .child(ui::heading(strings::gallery_badges(cx)))
                    .child(
                        div()
                            .flex_row()
                            .flex_wrap()
                            .gap(6.)
                            .child(ui::badge(strings::gallery_new(cx)).tone(ui::Variant::Primary))
                            .child(ui::badge(strings::gallery_beta(cx)))
                            .child(ui::badge(strings::gallery_deprecated(cx)).tone(ui::Variant::Danger)),
                    )
                    .child(
                        ui::list_row(strings::gallery_storage(cx))
                            .subtitle(strings::gallery_storage_used(cx, format!("{} GB", cx.format_number(12.4, 1))))
                            .detail(format!("{} GB", cx.format_number(64., 0))),
                    )
                    .child(ui::divider())
                    .child(
                        ui::list_row(strings::gallery_open_settings(cx))
                            .leading("⚙")
                            .on_click(navigate_to("/settings")),
                    ),
            ),
        )
    }
}

// --- Tab 3: settings (live theming) ---------------------------------------------------------

struct Settings {
    security: Entity<security::SecurityDemo>,
    pro: Entity<purchases::ProCard>,
}

/// A translated name.
type Label = fn(&App) -> String;

const ACCENTS: [(Label, u32); 4] = [
    (strings::settings_accents_indigo, 0x5B5BD6),
    (strings::settings_accents_blue, 0x0A84FF),
    (strings::settings_accents_green, 0x2E9E5B),
    (strings::settings_accents_orange, 0xE8730C),
];

/// Unlocked by Counter Pro (purchases.rs).
const PRO_ACCENTS: [(Label, u32); 2] = [
    (strings::settings_accents_pink, 0xD6336C),
    (strings::settings_accents_teal, 0x0C8599),
];

impl Render for Settings {
    fn render(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        let (screen, body) = page(strings::screens_settings(cx), cx);
        // Globals re-render the whole app when they change.
        let update = |f: fn(&mut Theme, f64)| {
            std::rc::Rc::new(move |e: &ChangeEvent, app: &mut App| {
                update_and_save_theme(app, |th| f(th, e.value))
            })
        };
        // Phones: one column. Tablets and up: a two-column grid whose
        // cards in a row are as tall as each other.
        let grid = div().gap(20.).md(|s| s.grid().cols(2));
        // Counter Pro's two colors, once bought (purchases.rs).
        let mut accents = ACCENTS.to_vec();
        if cx.owns(purchases::PRO) {
            accents.extend(PRO_ACCENTS);
        }
        screen.child(
            body.child(
                grid.child(self.security)
                    .child(self.pro)
                    .child(
                        ui::card()
                            .child(ui::heading(strings::settings_appearance(cx)))
                            .child(appearance_picker(&t, cx))
                            .child(ui::divider())
                            .child(
                                ui::switch(strings::settings_native(cx), t.prefer_native)
                                    .on_change(update(|th, v| th.prefer_native = v != 0.)),
                            )
                            .child(ui::divider())
                            .child(
                                ui::switch(strings::settings_square(cx), t.radius == 0.).on_change(
                                    update(|th, v| th.radius = if v != 0. { 0. } else { 10. }),
                                ),
                            ),
                    )
                    .child(
                        ui::card()
                            .child(ui::heading(strings::settings_accent(cx)))
                            .child(div().flex_row().flex_wrap().gap(12.).children(
                                accents.iter().map(|&(name, hex)| {
                                    let selected = t.accent == rgb(hex);
                                    div()
                                        .size(px(40.))
                                        .rounded(20.)
                                        .bg(rgb(hex))
                                        .when(selected, |d| d.border(3.).border_color(t.text))
                                        .accessibility_role(Role::Button)
                                        .accessibility_label(name(cx))
                                        .accessibility_checked(selected)
                                        .on_click(std::rc::Rc::new(
                                            move |_: &ClickEvent, app: &mut App| {
                                                update_and_save_theme(app, |th| {
                                                    th.accent = rgb(hex)
                                                })
                                            },
                                        ))
                                }),
                            )),
                    )
                    .child(language_card(cx))
                    .child(push::card(cx)),
            )
            .child(
                text(strings::settings_a11y_note(cx))
                    .text_size(13.)
                    .text_color(t.muted),
            ),
        )
    }
}

/// System / English / Français / العربية, plus formatting samples.
fn language_card(cx: &App) -> ui::Card {
    let t = Theme::of(cx);
    let current = cx.locale_choice().map(|l| l.language().to_string());
    let now = strings::now();
    let sample = strings::settings_sample(
        cx,
        cx.format_number(1234567.891, 2),
        cx.format_date(now, DateStyle::Medium),
        cx.format_time(now),
    );
    // The reference language first, each in its own language.
    let mut langs = strings::LANGUAGES.to_vec();
    langs.sort_by_key(|l| (*l != strings::FALLBACK, *l));
    let choices = std::iter::once((None, strings::settings_system(cx))).chain(
        langs
            .into_iter()
            .map(|l| (Some(l), strings::native_name(cx, l))),
    );
    ui::card()
        .child(ui::heading(strings::settings_language(cx)))
        .child(
            div()
                .flex_row()
                .flex_wrap()
                .gap(8.)
                .accessibility_role(Role::Group)
                .accessibility_label(strings::settings_language(cx))
                .children(choices.map(move |(tag, name)| {
                    ui::button(name)
                        .variant(if tag == current.as_deref() {
                            ui::Variant::Primary
                        } else {
                            ui::Variant::Secondary
                        })
                        .small()
                        .on_click(std::rc::Rc::new(move |_: &ClickEvent, app: &mut App| {
                            strings::choose(app, tag)
                        }))
                })),
        )
        .child(text(sample).text_size(13.).text_color(t.muted))
}

/// System / Light / Dark, as a group of toggle buttons.
fn appearance_picker(t: &Theme, cx: &App) -> prism::Div {
    let current = if t.follows_system {
        0
    } else if t.dark {
        2
    } else {
        1
    };
    div()
        .flex_row()
        .gap(8.)
        .accessibility_role(Role::Group)
        .accessibility_label(strings::settings_appearance(cx))
        .children(
            [
                strings::settings_system(cx),
                strings::settings_light(cx),
                strings::settings_dark(cx),
            ]
            .into_iter()
            .enumerate()
            .map(move |(i, name)| {
                ui::button(name)
                    .variant(if i == current {
                        ui::Variant::Primary
                    } else {
                        ui::Variant::Secondary
                    })
                    .small()
                    .on_click(std::rc::Rc::new(move |_: &ClickEvent, app: &mut App| {
                        update_and_save_theme(app, |th| {
                            let keep = (th.accent, th.radius, th.prefer_native, th.follows_system);
                            *th = match i {
                                0 => Theme::system(),
                                1 => Theme::light(),
                                _ => Theme::dark(),
                            };
                            th.radius = keep.1;
                            th.prefer_native = keep.2;
                            // Keep a custom accent, unless it was the theme default.
                            if !keep.3
                                && keep.0 != Theme::light().accent
                                && keep.0 != Theme::dark().accent
                            {
                                th.accent = keep.0;
                            }
                        })
                    }))
            }),
        )
}

/// Theme saved as `mode;accent;radius;native` (mode: system | light | dark).
fn load_theme(cx: &mut App) -> Theme {
    let saved = cx.storage().get("theme").unwrap_or_default();
    let mut parts = saved.split(';');
    let mut theme = match parts.next() {
        Some("light") => Theme::light(),
        Some("dark") => Theme::dark(),
        _ => Theme::system(),
    };
    if let Some(hex) = parts.next().and_then(|h| u32::from_str_radix(h, 16).ok()) {
        theme.accent = rgb(hex);
    }
    if let Some(r) = parts.next().and_then(|r| r.parse().ok()) {
        theme.radius = r;
    }
    theme.prefer_native = parts.next() == Some("1");
    theme
}

/// Edits the theme and remembers it.
fn update_and_save_theme(cx: &mut App, f: impl FnOnce(&mut Theme)) {
    ui::update_theme(cx, f);
    let t = Theme::of(cx);
    let mode = if t.follows_system {
        "system"
    } else if t.dark {
        "dark"
    } else {
        "light"
    };
    // Only fixed (non-adaptive) accents are custom choices worth saving.
    let accent = if t.accent.dark.is_none() {
        format!(
            "{:06x}",
            ((t.accent.r * 255.) as u32) << 16
                | ((t.accent.g * 255.) as u32) << 8
                | (t.accent.b * 255.) as u32
        )
    } else {
        String::new()
    };
    let value = format!(
        "{mode};{accent};{};{}",
        t.radius,
        if t.prefer_native { 1 } else { 0 }
    );
    cx.storage().set("theme", &value);
}

/// Asks before deleting (a native alert), then goes back if needed.
fn confirm_delete(cx: &mut App, store: Entity<Store>, id: u64) {
    let title = store
        .read(cx)
        .get(id)
        .map(|t| t.title.clone())
        .unwrap_or_default();
    cx.show_alert(
        Alert::new(strings::todo_delete_title(cx, &title))
            .message(strings::todo_delete_message(cx))
            .destructive(
                strings::todo_delete(cx),
                std::rc::Rc::new(move |_: &ClickEvent, app: &mut App| {
                    // The row slides out, the ones below move up.
                    app.with_animation(Transition::spring(400), |app| {
                        store.update(app, |s, cx| s.delete(id, cx))
                    });
                    if app.current_path() == Some(&format!("/todos/{id}")) {
                        app.back();
                    }
                }),
            )
            .cancel(strings::todo_cancel(cx)),
    );
}

// --- Sheet: new todo -----------------------------------------------------------------

struct NewTodo {
    store: Entity<Store>,
    title: String,
}

impl Render for NewTodo {
    fn render(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let (screen, body) = page(strings::screens_new_todo(cx), cx);
        let empty = self.title.trim().is_empty();
        screen.child(
            body.child(
                ui::card()
                    .child(
                        ui::text_field(strings::todos_title_label(cx), self.title.clone())
                            .placeholder(strings::todos_placeholder(cx))
                            .on_input(
                                cx.listener(|this, e: &InputEvent, _| this.title = e.value.clone()),
                            ),
                    )
                    .child(
                        ui::button(strings::todos_add_todo(cx))
                            .full_width()
                            .disabled(empty)
                            .on_click(cx.listener(|this, _, cx| {
                                let title = this.title.trim().to_string();
                                this.store.update(cx, |s, cx| s.add(title, cx));
                                cx.dismiss();
                            })),
                    ),
            ),
        )
    }
}

// --- Screen: 10,000-row virtualized list ---------------------------------------------

struct LongList {
    list: Entity<VirtualList>,
}

impl LongList {
    fn new(cx: &mut Context<Self>) -> Self {
        let list = VirtualList::new(cx, 10_000, 56., |i, cx| {
            let t = Theme::of(cx);
            div()
                .flex_row()
                .items_center()
                .gap(12.)
                .px(20.)
                .h_full()
                .child(
                    text(cx.format_number((i + 1) as f64, 0))
                        .text_color(t.accent)
                        .bold()
                        .min_w(px(56.)),
                )
                .child(
                    text(strings::list_row(
                        cx,
                        cx.format_number((i + 1) as f64, 0),
                        cx.format_number(10_000., 0),
                    ))
                    .text_color(t.text),
                )
        });
        LongList { list }
    }
}

impl Render for LongList {
    fn render(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        screen(strings::screens_rows(cx, cx.format_number(10_000., 0)))
            .bg(t.background)
            .child(self.list)
    }
}
