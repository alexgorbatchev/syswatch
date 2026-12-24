// How to photograph each entry of site/entries.js. `node refresh.mjs --help` lists the commands.
//
// Every picture is a scene of the made-up computers in crates/{gui,mobile}/examples. A target is
// a box of the window in logical pixels: x, y, width and height.
const box = (x, y, width, height) => ({ x, y, width, height });

export default {
  root: new URL("..", import.meta.url),

  scenes: {
    desktop: ["just", "gui", "screenshots"],
    phone: ["just", "mobile", "screenshots"],
  },

  // `tolerance` is for a process ID, which differs in every run.

  // Media files hold this many pixels for each pixel of `size` in site/entries.js.
  scale: 2,

  screens: {
    Overview: { scene: "desktop/overview" },
    "All Hosts": { scene: "desktop/all-hosts" },
    "CPU view": { scene: "desktop/cpu-narrow" },
    "Details of a process": { scene: "desktop/details-command" },
    "Phone, first screen": { scene: "phone/hosts" },
    "Phone, one computer": { scene: "phone/host", parts: { P08: box(16, 73, 379, 91) } },
  },

  captures: {
    W01: { source: ["crates/gui/src/window/toolbar.rs#fn toolbar(", "crates/gui/src/window/toolbar.rs#fn view_buttons("], scene: "desktop/overview", target: box(12, 6, 807, 34), spotlight: true },
    W02: {
      source: "crates/gui/src/window/toolbar.rs#fn machines(",
      scene: "desktop/all-hosts-machines",
      target: box(702, 40, 206, 372),
      spotlight: true,
    },
    W03: {
      source: "crates/gui/src/window/toolbar.rs#fn self_usage(",
      scene: "desktop/overview",
      target: box(1086, 10, 122, 26),
      spotlight: true,
    },
    W04: {
      source: "crates/gui/src/window/look.rs",
      scene: "desktop/history-narrow",
      target: box(0, 45, 820, 37),
    },
    W05: {
      source: ["crates/gui/src/window/host_bar.rs#fn bar(", "crates/gui/src/window/host_bar.rs#fn about("],
      scene: "desktop/host-narrow",
      target: box(0, 46, 640, 40),
      spotlight: true,
    },
    W06: {
      source: ["crates/gui/src/window/connection.rs#fn banner(", "crates/gui/src/window/connection.rs#fn lost("],
      scene: "desktop/host-lost-tooltip-narrow",
      target: box(0, 86, 640, 130),
    },
    W07: {
      source: ["crates/gui/src/window/settings.rs#fn dialog(", "crates/gui/src/window/settings.rs#fn theme_choice(", "crates/gui/src/window/settings.rs#fn charts_choice(", "crates/gui/src/window/settings.rs#fn keep("],
      scene: "desktop/settings",
      target: box(480, 262, 440, 414),
      tolerance: 0.002,
    },
    W08: { source: "crates/gui/src/window/shortcuts.rs", scene: "desktop/shortcuts", target: box(480, 36, 440, 300) },
    C01: { source: ["crates/gui/src/window/cards.rs#fn cpu(", "crates/gui/src/window/cards.rs#fn card("], scene: "desktop/overview", target: box(12, 58, 335, 280), spotlight: true },
    C02: { source: ["crates/gui/src/window/cards.rs#fn memory(", "crates/gui/src/window/cards.rs#fn card("], scene: "desktop/overview", target: box(359, 58, 335, 280), spotlight: true },
    C03: { source: ["crates/gui/src/window/cards.rs#fn network(", "crates/gui/src/window/cards.rs#fn card("], scene: "desktop/overview", target: box(706, 58, 335, 280), spotlight: true },
    C04: { source: ["crates/gui/src/window/cards.rs#fn disk(", "crates/gui/src/window/cards.rs#fn card("], scene: "desktop/overview", target: box(1053, 58, 335, 280), spotlight: true },
    C05: {
      source: ["crates/gui/src/window/cards.rs#fn cpu(", "crates/gui/src/components/bars.rs"],
      scene: "desktop/overview",
      target: box(26, 256, 308, 42),
      spotlight: true,
    },
    C06: {
      source: "crates/gui/src/window/cursor.rs",
      scene: "desktop/history-point",
      target: box(359, 58, 335, 280),
    },
    C07: {
      source: ["crates/gui/src/components/bars.rs", "crates/gui/src/components/chart.rs#fn paint_bars("],
      scene: "desktop/overview-bars",
      target: box(12, 58, 335, 280),
    },
    C08: {
      source: "crates/gui/src/components/chart.rs#fn paint_chart(",
      scene: "desktop/charts-film",
      target: box(12, 58, 335, 280),
      seconds: 3,
    },
    V01: { source: ["crates/gui/src/window/pages.rs#fn vitals(", "crates/gui/src/window/pages.rs#fn readings("], scene: "desktop/cpu-narrow", target: box(12, 330, 616, 142) },
    V02: { source: "crates/gui/src/window/pages.rs#fn core(", scene: "desktop/cpu-narrow", target: box(12, 483, 616, 277) },
    V03: { source: "crates/gui/src/window/pages.rs#fn memory(", scene: "desktop/memory-narrow", target: box(12, 488, 616, 157) },
    V04: { source: "crates/gui/src/window/pages.rs#fn network(", scene: "desktop/network-narrow", target: box(12, 608, 616, 142) },
    V05: { source: "crates/gui/src/window/pages.rs#fn disk(", scene: "desktop/disk-narrow", target: box(12, 628, 616, 122) },
    V06: {
      source: "crates/gui/src/window/disk_space.rs#fn render(",
      scene: "desktop/disk-analysis",
      target: box(730, 196, 646, 260),
    },
    L01: {
      source: ["crates/gui/src/window/processes.rs#fn row_line(", "crates/gui/src/window/processes.rs#fn line(", "crates/gui/src/window/processes.rs#fn cell("],
      scene: "desktop/overview",
      target: box(27, 489, 614, 26),
      spotlight: true,
    },
    L02: {
      source: "crates/gui/src/window/section.rs#fn header(",
      scene: "desktop/overview",
      target: box(27, 468, 230, 16),
      spotlight: true,
    },
    L03: {
      source: ["crates/gui/src/window/processes.rs#fn head(", "crates/gui/src/window/processes.rs#fn headers("],
      scene: "desktop/processes-column-tooltip",
      target: box(400, 100, 320, 100),
      spotlight: true,
    },
    L04: {
      source: ["crates/gui/src/window/processes.rs#fn head(", "crates/gui/src/window/processes.rs#fn sort("],
      scene: "desktop/sort-cpu",
      target: box(358, 392, 120, 152),
      spotlight: true,
    },
    L05: {
      source: ["crates/gui/src/window/processes.rs#fn fit_charts(", "crates/gui/src/window/processes.rs#fn minimum_chart_width("],
      scene: "desktop/overview",
      target: box(352, 438, 288, 26),
      spotlight: true,
    },
    L06: { source: ["crates/gui/src/window/processes.rs#fn tree_row(", "crates/gui/src/window/processes.rs#fn tree("], scene: "desktop/processes", target: box(27, 196, 460, 184) },
    L07: {
      source: ["crates/gui/src/window/processes.rs#fn system_toggle(", "crates/gui/src/window/processes.rs#fn key_menu_place("],
      scene: "desktop/overview",
      target: box(748, 361, 254, 26),
      spotlight: true,
    },
    L08: {
      source: "crates/gui/src/window/finder.rs",
      scene: "desktop/find",
      target: box(705, 361, 238, 26),
      spotlight: true,
    },
    L09: {
      source: ["crates/gui/src/window/finder.rs", "crates/gui/src/components/marked.rs"],
      scene: "desktop/find",
      target: box(27, 418, 460, 250),
    },
    L10: {
      source: "crates/gui/src/window/row_menu.rs",
      scene: "desktop/row-menu",
      target: box(51, 489, 217, 289),
      spotlight: true,
    },
    L11: {
      source: ["crates/gui/src/window/row_menu.rs", "crates/gui/src/window/ending.rs#fn item<"],
      scene: "desktop/row-menu-kill",
      target: box(270, 489, 260, 317),
      spotlight: true,
    },
    L12: { source: ["crates/gui/src/window/ending.rs#fn question(", "crates/gui/src/window/ending.rs#fn dialog("], scene: "desktop/kill-hang-up", target: box(480, 368, 440, 204) },
    L13: {
      source: ["crates/gui/src/window/section.rs#fn hover(", "crates/gui/src/window/section.rs#fn follow(", "crates/gui/src/window/section.rs#fn light("],
      scene: "desktop/section",
      target: box(27, 512, 500, 184),
    },
    L14: {
      source: ["crates/gui/src/window/processes.rs#fn select(", "crates/gui/src/window/processes.rs#fn toggle("],
      scene: "desktop/several",
      target: box(27, 482, 460, 216),
    },
    L15: {
      source: "crates/gui/src/window/process_activity.rs",
      scene: "desktop/activity-film",
      target: box(27, 130, 560, 384),
      seconds: 6,
    },
    L16: {
      source: ["crates/gui/src/window/processes.rs#fn row_label(", "crates/gui/src/window/processes.rs#fn row_icon("],
      scene: "desktop/workloads-after",
      target: box(27, 146, 440, 102),
    },
    D01: {
      source: "crates/gui/src/window/details/mod.rs#fn heading(",
      scene: "desktop/overview",
      target: box(1040, 362, 338, 25),
      spotlight: true,
    },
    D02: {
      source: ["crates/gui/src/window/details/tiles.rs#fn tiles(", "crates/gui/src/window/details/tiles.rs#fn meters("],
      scene: "desktop/overview",
      target: box(1042, 390, 332, 70),
      spotlight: true,
    },
    D03: {
      source: ["crates/gui/src/window/details/tree.rs#fn tree_row(", "crates/gui/src/window/details/tree.rs#fn lines("],
      scene: "desktop/overview",
      target: box(1036, 468, 346, 260),
    },
    D04: {
      source: ["crates/gui/src/window/details/tree.rs#fn unfold(", "crates/gui/src/window/details/tip.rs"],
      scene: "desktop/details-tooltip",
      target: box(828, 545, 548, 212),
    },
    D05: {
      source: "crates/gui/src/window/details/facts.rs#fn command(",
      scene: "desktop/details-command",
      target: box(1042, 470, 332, 58),
      spotlight: true,
    },
    D06: {
      source: ["crates/gui/src/window/details/facts.rs#fn fact(", "crates/gui/src/window/details/facts.rs#fn list("],
      scene: "desktop/details-command",
      target: box(1042, 538, 332, 146),
    },
    D07: {
      source: ["crates/gui/src/window/details/facts.rs#fn sessions(", "crates/gui/src/window/details/facts.rs#fn guessed("],
      scene: "desktop/sessions-guessed",
      target: box(1042, 528, 332, 160),
    },
    H01: { source: ["crates/gui/src/window/fleet/tile.rs#fn tile(", "crates/gui/src/window/fleet/tile.rs#fn readings("], scene: "desktop/all-hosts", target: box(359, 58, 335, 276) },
    H02: { source: "crates/gui/src/window/fleet/tile.rs#fn waiting(", scene: "desktop/all-hosts", target: box(12, 342, 335, 276) },
    H03: {
      source: ["crates/gui/src/window/fleet/list.rs#fn columns(", "crates/gui/src/window/fleet/list.rs#fn head("],
      scene: "desktop/all-hosts",
      target: box(408, 668, 470, 124),
      spotlight: true,
    },
    H04: { source: "crates/gui/src/window/host_list.rs", scene: "desktop/hosts", target: box(480, 350, 440, 244) },
    H05: { source: ["crates/gui/src/window/host_form.rs#fn render(", "crates/gui/src/window/host_form.rs#fn choose("], scene: "desktop/add-host", target: box(480, 222, 440, 496) },
    H06: {
      source: ["crates/gui/src/window/connection.rs#fn busy(", "crates/gui/src/window/connection.rs#fn page("],
      scene: "desktop/host-connecting",
      target: box(560, 420, 280, 130),
    },
    H07: {
      source: ["crates/gui/src/window/connection.rs#fn asks(", "crates/gui/src/window/connection.rs#fn prompt("],
      scene: "desktop/host-password",
      target: box(480, 364, 440, 212),
    },
    H08: { source: ["crates/gui/src/window/connection.rs#fn asks(", "crates/gui/src/window/connection.rs#fn prompt("], scene: "desktop/host-key", target: box(480, 340, 440, 258) },
    H09: {
      source: ["crates/gui/src/window/connection.rs#fn page(", "crates/gui/src/window/connection.rs#fn centered("],
      scene: "desktop/host-failed",
      target: box(530, 396, 340, 204),
    },
    H10: {
      source: "crates/gui/src/window/connection.rs#fn install(",
      scene: "desktop/host-install",
      target: box(480, 338, 440, 264),
    },
    H11: { source: ["crates/gui/src/window/phone.rs#fn render(", "crates/gui/src/window/phone.rs#fn waiting_for(", "crates/gui/src/window/phone.rs#fn taken("], scene: "desktop/phone-taken", target: box(480, 330, 440, 282) },
    H12: { source: ["crates/gui/src/window/phone.rs#fn outcome(", "crates/gui/src/window/phone.rs#fn let_in_so_far("], scene: "desktop/phone-let-in", target: box(480, 312, 440, 318) },
    P01: { source: "crates/mobile/src/app.rs#fn tile(", scene: "phone/hosts", target: box(16, 80, 379, 276) },
    P02: { source: "crates/mobile/src/app.rs#fn waiting(", scene: "phone/hosts", target: box(16, 665, 379, 175) },
    P03: { source: "crates/mobile/src/app.rs#fn ways(", scene: "phone/none", target: box(8, 88, 395, 350) },
    P04: { source: ["crates/mobile/src/app.rs#fn ways(", "crates/mobile/src/app.rs#fn add("], scene: "phone/add", target: box(0, 484, 411, 356) },
    P05: { source: "crates/mobile/src/pair.rs#fn render(", scene: "phone/pair", target: box(0, 6, 411, 444) },
    P06: { source: "crates/mobile/src/pair.rs#fn code(", scene: "phone/code", target: box(0, 462, 411, 378) },
    P07: { source: "crates/mobile/src/form.rs", scene: "phone/form", target: box(8, 60, 395, 416) },
    P08: {
      source: ["crates/mobile/src/list.rs#fn tiles(", "crates/gui/src/components/chart.rs#fn paint_chart("],
      scene: "phone/charts-film",
      target: box(16, 73, 379, 91),
      spotlight: true,
      seconds: 3,
    },
    P09: { source: ["crates/mobile/src/list.rs#fn head(", "crates/mobile/src/list.rs#fn sort("], scene: "phone/host", target: box(8, 174, 395, 30), spotlight: true },
    P10: { source: "crates/mobile/src/list.rs#fn row(", scene: "phone/host", target: box(0, 214, 411, 240) },
    P11: { source: ["crates/mobile/src/app.rs#fn content(", "crates/mobile/src/app.rs#fn measured(", "crates/mobile/src/app.rs#fn about("], scene: "phone/row", target: box(0, 0, 411, 330) },
    P12: { source: "crates/mobile/src/app.rs#fn ends(", scene: "phone/kill", target: box(0, 82, 411, 440) },
    P13: { source: ["crates/mobile/src/app.rs#fn kill_title(", "crates/mobile/src/app.rs#fn ask_to_signal("], scene: "phone/confirm", target: box(0, 540, 411, 300) },
    P14: { source: ["crates/mobile/src/app.rs#fn asked(", "crates/mobile/src/app.rs#fn show_host("], scene: "phone/host-none", target: box(0, 440, 411, 400) },
    P15: { source: "crates/mobile/src/app.rs#fn question(", scene: "phone/question", target: box(0, 520, 411, 320) },
    P16: { source: ["crates/mobile/src/app.rs#fn show_key(", "crates/mobile/src/app.rs#fn key("], scene: "phone/key", target: box(0, 438, 411, 402) },
    P17: { source: "crates/mobile/src/app.rs#fn tell(", scene: "phone/copied", target: box(16, 768, 379, 58), spotlight: true },
    P18: { source: ["crates/mobile/src/update.rs#fn view(", "crates/mobile/src/update.rs#fn line(", "crates/mobile/src/update.rs#fn note("], scene: "phone/update-available", target: box(16, 451, 379, 267) },
  },
};
