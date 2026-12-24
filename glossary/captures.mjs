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

  // Media files hold this many pixels for each pixel of `size` in site/entries.js.
  scale: 2,

  // `tolerance` is for text that differs in every run: times of day, a process ID in a path and
  // the key of the phone.
  captures: {
    W01: { source: "crates/gui/src/window/toolbar.rs", scene: "desktop/overview", target: box(12, 6, 807, 34), spotlight: true },
    W02: {
      source: "crates/gui/src/window/toolbar.rs",
      scene: "desktop/all-hosts-machines",
      target: box(702, 40, 206, 372),
      spotlight: true,
    },
    W03: {
      source: "crates/gui/src/window/toolbar.rs",
      scene: "desktop/overview",
      target: box(1086, 10, 122, 26),
      spotlight: true,
    },
    W04: {
      source: ["crates/gui/src/window/look.rs"],
      scene: "desktop/history-narrow",
      target: box(0, 45, 820, 37),
      tolerance: 0.02,
    },
    W05: {
      source: "crates/gui/src/window/host_bar.rs",
      scene: "desktop/host-narrow",
      target: box(0, 46, 640, 40),
      spotlight: true,
    },
    W06: {
      source: "crates/gui/src/window/connection.rs",
      scene: "desktop/host-lost-tooltip-narrow",
      target: box(0, 86, 640, 130),
    },
    W07: {
      source: "crates/gui/src/window/settings.rs",
      scene: "desktop/settings",
      target: box(480, 262, 440, 414),
      tolerance: 0.01,
    },
    W08: { source: "crates/gui/src/window/shortcuts.rs", scene: "desktop/shortcuts", target: box(480, 36, 440, 300) },
    C01: { source: "crates/gui/src/window/cards.rs", scene: "desktop/overview", target: box(12, 58, 335, 280) },
    C02: { source: "crates/gui/src/window/cards.rs", scene: "desktop/overview", target: box(359, 58, 335, 280) },
    C03: { source: "crates/gui/src/window/cards.rs", scene: "desktop/overview", target: box(706, 58, 335, 280) },
    C04: { source: "crates/gui/src/window/cards.rs", scene: "desktop/overview", target: box(1053, 58, 335, 280) },
    C05: {
      source: "crates/gui/src/window/cards.rs",
      scene: "desktop/overview",
      target: box(26, 256, 308, 42),
      spotlight: true,
    },
    C06: {
      source: "crates/gui/src/window/cursor.rs",
      scene: "desktop/history-point",
      target: box(359, 58, 335, 280),
      tolerance: 0.02,
    },
    C07: {
      source: ["crates/gui/src/components/bars.rs", "crates/gui/src/components/plot.rs"],
      scene: "desktop/overview-bars",
      target: box(12, 58, 335, 280),
    },
    C08: {
      source: ["crates/gui/src/components/chart.rs", "crates/gui/src/window/cards.rs"],
      scene: "desktop/charts-film",
      target: box(12, 58, 335, 280),
      seconds: 3,
    },
    V01: { source: "crates/gui/src/window/pages.rs", scene: "desktop/cpu-narrow", target: box(12, 330, 616, 142) },
    V02: { source: "crates/gui/src/window/pages.rs", scene: "desktop/cpu-narrow", target: box(12, 483, 616, 277) },
    V03: { source: "crates/gui/src/window/pages.rs", scene: "desktop/memory-narrow", target: box(12, 488, 616, 157) },
    V04: { source: "crates/gui/src/window/pages.rs", scene: "desktop/network-narrow", target: box(12, 608, 616, 142) },
    V05: { source: "crates/gui/src/window/pages.rs", scene: "desktop/disk-narrow", target: box(12, 628, 616, 122) },
    V06: {
      source: "crates/gui/src/window/disk_space.rs",
      scene: "desktop/disk-analysis",
      target: box(730, 196, 646, 260),
    },
    L01: {
      source: "crates/gui/src/window/processes.rs",
      scene: "desktop/overview",
      target: box(27, 489, 614, 26),
      spotlight: true,
    },
    L02: {
      source: "crates/gui/src/window/section.rs",
      scene: "desktop/overview",
      target: box(27, 468, 230, 16),
      spotlight: true,
    },
    L03: {
      source: "crates/gui/src/window/processes.rs",
      scene: "desktop/processes-column-tooltip",
      target: box(400, 100, 320, 100),
      spotlight: true,
    },
    L04: {
      source: "crates/gui/src/window/processes.rs",
      scene: "desktop/sort-cpu",
      target: box(358, 392, 120, 152),
      spotlight: true,
    },
    L05: {
      source: ["crates/gui/src/window/processes.rs", "crates/gui/src/components/chart.rs"],
      scene: "desktop/overview",
      target: box(352, 438, 288, 78),
      spotlight: true,
    },
    L06: { source: "crates/gui/src/window/processes.rs", scene: "desktop/processes", target: box(27, 196, 460, 184) },
    L07: {
      source: "crates/gui/src/window/processes.rs",
      scene: "desktop/overview",
      target: box(748, 361, 254, 26),
      spotlight: true,
    },
    L08: {
      source: "crates/gui/src/window/finder.rs",
      scene: "desktop/find",
      target: box(572, 361, 374, 26),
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
      source: "crates/gui/src/window/row_menu.rs",
      scene: "desktop/row-menu-kill",
      target: box(270, 489, 260, 317),
      spotlight: true,
    },
    L12: { source: "crates/gui/src/window/ending.rs", scene: "desktop/kill-hang-up", target: box(480, 368, 440, 204) },
    L13: {
      source: "crates/gui/src/window/section.rs",
      scene: "desktop/section",
      target: box(27, 512, 500, 184),
    },
    L14: {
      source: ["crates/gui/src/window/processes.rs", "crates/gui/src/window/row_menu.rs"],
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
      source: "crates/gui/src/window/processes.rs",
      scene: "desktop/workloads-after",
      target: box(27, 146, 440, 102),
    },
    D01: {
      source: "crates/gui/src/window/details/mod.rs",
      scene: "desktop/overview",
      target: box(1040, 362, 338, 25),
      spotlight: true,
    },
    D02: {
      source: "crates/gui/src/window/details/tiles.rs",
      scene: "desktop/overview",
      target: box(1042, 390, 332, 70),
      spotlight: true,
    },
    D03: {
      source: "crates/gui/src/window/details/tree.rs",
      scene: "desktop/overview",
      target: box(1036, 468, 346, 260),
    },
    D04: {
      source: ["crates/gui/src/window/details/tree.rs", "crates/gui/src/window/details/tip.rs"],
      scene: "desktop/details-tooltip",
      target: box(828, 545, 548, 212),
    },
    D05: {
      source: "crates/gui/src/window/details/facts.rs",
      scene: "desktop/details-command",
      target: box(1042, 470, 332, 58),
      spotlight: true,
    },
    D06: {
      source: "crates/gui/src/window/details/facts.rs",
      scene: "desktop/details-command",
      target: box(1042, 538, 332, 146),
    },
    D07: {
      source: "crates/gui/src/window/details/sessions.rs",
      scene: "desktop/sessions-guessed",
      target: box(1042, 528, 332, 160),
    },
    H01: { source: "crates/gui/src/window/fleet/tile.rs", scene: "desktop/all-hosts", target: box(359, 58, 335, 276) },
    H02: { source: "crates/gui/src/window/fleet/tile.rs", scene: "desktop/all-hosts", target: box(12, 342, 335, 276) },
    H03: {
      source: "crates/gui/src/window/fleet/list.rs",
      scene: "desktop/all-hosts",
      target: box(408, 668, 470, 124),
      spotlight: true,
    },
    H04: { source: "crates/gui/src/window/host_list.rs", scene: "desktop/hosts", target: box(480, 350, 440, 244) },
    H05: { source: "crates/gui/src/window/host_form.rs", scene: "desktop/add-host", target: box(480, 222, 440, 496) },
    H06: {
      source: "crates/gui/src/window/connection.rs",
      scene: "desktop/host-connecting",
      target: box(560, 420, 280, 130),
    },
    H07: {
      source: "crates/gui/src/window/connection.rs",
      scene: "desktop/host-password",
      target: box(480, 364, 440, 212),
    },
    H08: { source: "crates/gui/src/window/connection.rs", scene: "desktop/host-key", target: box(480, 340, 440, 258) },
    H09: {
      source: "crates/gui/src/window/connection.rs",
      scene: "desktop/host-failed",
      target: box(530, 396, 340, 204),
    },
    H10: {
      source: "crates/gui/src/window/connection.rs",
      scene: "desktop/host-install",
      target: box(480, 338, 440, 264),
    },
    H11: { source: "crates/gui/src/window/phone.rs", scene: "desktop/phone-taken", target: box(480, 330, 440, 282) },
    H12: { source: "crates/gui/src/window/phone.rs", scene: "desktop/phone-let-in", target: box(480, 312, 440, 318) },
    P01: { source: "crates/mobile/src/app", scene: "phone/hosts", target: box(16, 80, 379, 276) },
    P02: { source: "crates/mobile/src/app", scene: "phone/hosts", target: box(16, 665, 379, 175) },
    P03: { source: "crates/mobile/src/app", scene: "phone/none", target: box(8, 88, 395, 350) },
    P04: { source: "crates/mobile/src/app", scene: "phone/add", target: box(0, 484, 411, 356) },
    P05: { source: "crates/mobile/src/pair.rs", scene: "phone/pair", target: box(0, 6, 411, 444) },
    P06: { source: "crates/mobile/src/pair.rs", scene: "phone/code", target: box(0, 462, 411, 378) },
    P07: { source: "crates/mobile/src/form.rs", scene: "phone/form", target: box(8, 60, 395, 416) },
    P08: {
      source: "crates/mobile/src/parts.rs",
      scene: "phone/charts-film",
      target: box(16, 73, 379, 91),
      spotlight: true,
      seconds: 3,
    },
    P09: { source: "crates/mobile/src/list.rs", scene: "phone/host", target: box(8, 174, 395, 30), spotlight: true },
    P10: { source: "crates/mobile/src/list.rs", scene: "phone/host", target: box(0, 214, 411, 240) },
    P11: { source: "crates/mobile/src/app", scene: "phone/row", target: box(0, 0, 411, 330) },
    P12: { source: "crates/mobile/src/app", scene: "phone/kill", target: box(0, 82, 411, 440) },
    P13: { source: "crates/mobile/src/app", scene: "phone/confirm", target: box(0, 540, 411, 300) },
    P14: { source: "crates/mobile/src/app", scene: "phone/host-none", target: box(0, 440, 411, 400) },
    P15: { source: "crates/mobile/src/app", scene: "phone/question", target: box(0, 520, 411, 320), tolerance: 0.02 },
    P16: { source: "crates/mobile/src/app", scene: "phone/key", target: box(0, 438, 411, 402), tolerance: 0.03 },
    P17: { source: "crates/mobile/src/app", scene: "phone/copied", target: box(16, 768, 379, 58), spotlight: true },
    P18: { source: "crates/mobile/src/update.rs", scene: "phone/update-available", target: box(16, 451, 379, 267) },
  },
};
