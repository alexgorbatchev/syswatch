// Codes are permanent. Requests, links and media files all refer to them.
export const title = "SysWatch Glossary";
export const intro =
  "Use a name or code to ask for changes, like “Make L01 taller.” Each example lists what you can adjust.";
export const app = { name: "SysWatch", href: "https://github.com/alexgorbatchev/syswatch" };

// The part of the interface each example shows, in CSS pixels.
export const size = { width: 480, height: 288 };

// The first letter of each code selects its group.
export const groups = {
  W: "Window",
  C: "Charts",
  V: "Views",
  L: "Processes",
  D: "Details",
  H: "Hosts",
  P: "Phone",
};

// Codes of removed entries. Never give one to something else.
export const retired = [];

export const entries = [
  {
    code: "W01",
    name: "Toolbar",
    description: "The row along the top of the window: a button for each view, then the computer menu.",
    adjustments: [
      ["Order", "Which view comes first."],
      ["Labels", "When names give way to icons alone in a narrow window."],
    ],
    keywords: "tabs navigation menu bar title bar",
  },
  {
    code: "W02",
    name: "Computer menu",
    description: "Opens from the name of the computer in the toolbar and lists All Hosts, this computer and every saved host.",
    adjustments: [
      ["Grouping", "How computers and commands are parted."],
      ["Status", "What is told about each host in the list."],
    ],
    keywords: "host picker switcher dropdown",
  },
  {
    code: "W03",
    name: "SysWatch’s own usage",
    description: "The CPU and memory that SysWatch and its helpers use, at the right of the toolbar beside the uptime.",
    adjustments: [
      ["Warning colors", "The CPU use at which it turns amber or red."],
      ["Visibility", "At which window widths it is left out."],
    ],
    keywords: "self usage readout",
  },
  {
    code: "W04",
    name: "Looking Back bar",
    description:
      "Stays under the toolbar while the window shows a past moment, with its time, arrows to step and the way back.",
    adjustments: [
      ["Color", "How strongly it says that this is not now."],
      ["Steps", "How far each arrow moves."],
    ],
    keywords: "history time travel past banner",
  },
  {
    code: "W05",
    name: "Host bar",
    description:
      "Names another computer over its views, with its system and uptime and the buttons to leave it.",
    adjustments: [
      ["Details", "What is told about the host."],
      ["Buttons", "Which actions stay within reach."],
    ],
    keywords: "remote header connection",
  },
  {
    code: "W06",
    name: "Connection notice",
    description:
      "A strip across the window when a host is lost while its last readings stay. Its tooltip has the error of SSH.",
    adjustments: [
      ["Color", "How urgent it looks."],
      ["Wording", "How much it says before the tooltip."],
    ],
    keywords: "banner warning disconnected offline error",
  },
  {
    code: "W07",
    name: "Settings",
    description: "The dialog for the theme, how charts are drawn, and how much of the past is kept.",
    adjustments: [
      ["Choices", "The steps offered for each setting."],
      ["Order", "Which settings come first."],
    ],
    keywords: "preferences options dialog",
  },
  {
    code: "W08",
    name: "Keyboard shortcuts",
    description: "The list of every key, over the window after pressing ? or the keyboard button.",
    adjustments: [
      ["Grouping", "How related keys are kept together."],
      ["Columns", "How many lists stand side by side."],
    ],
    keywords: "hotkeys help keys",
    note: "The upper part of the list",
  },
  {
    code: "C01",
    name: "CPU card",
    description:
      "Processor use over the last minutes, with a bar for each thread and power, temperature and pressure below.",
    adjustments: [
      ["Chart height", "How much room the past gets."],
      ["Footer", "Which readings stand below the bars."],
    ],
    keywords: "processor load panel",
  },
  {
    code: "C02",
    name: "Memory card",
    description: "Memory in use over the last minutes, with a bar for its share and what is free and swapped.",
    adjustments: [
      ["Unit", "How sizes are written."],
      ["Warning colors", "The use at which the bar changes color."],
    ],
    keywords: "RAM panel",
  },
  {
    code: "C03",
    name: "Network card",
    description: "Download above the line and upload below it, with the peaks and the number of links.",
    adjustments: [
      ["Colors", "Which color stands for each direction."],
      ["Scale", "How the height of the chart follows the traffic."],
    ],
    keywords: "traffic bandwidth panel mirrored",
  },
  {
    code: "C04",
    name: "Disk card",
    description: "Reads above the line and writes below it, with a bar for how full each volume is.",
    adjustments: [
      ["Colors", "Which color stands for each direction."],
      ["Volumes", "How many are listed and in which order."],
    ],
    keywords: "storage drive panel",
  },
  {
    code: "C05",
    name: "Core bars",
    description: "One bar for each thread in the CPU card, blue below 80%, amber from there and red from 95%.",
    adjustments: [
      ["Thresholds", "The load at which the color changes."],
      ["Height", "How tall the bars are."],
    ],
    keywords: "threads equalizer",
  },
  {
    code: "C06",
    name: "Chart guide",
    description:
      "Follows the pointer over a chart and marks the same moment, with its time and reading, on every other one.",
    adjustments: [
      ["Marks", "How the line and the dots are drawn."],
      ["Reading", "Where the value at that moment is shown."],
    ],
    keywords: "hover crosshair cursor scrubber",
  },
  {
    code: "C07",
    name: "Bar charts",
    description:
      "How the large charts look when Settings chose bars instead of lines. The newest bar keeps a cap at its highest reading.",
    adjustments: [
      ["Width", "How wide bars and the gaps between them are."],
      ["Fading", "How much fainter finished bars are."],
    ],
    keywords: "histogram columns",
  },
  {
    code: "C08",
    name: "Moving charts",
    description: "Every chart advances to the left as readings arrive, with the newest at its right edge.",
    adjustments: [
      ["Pace", "How often a chart advances."],
      ["Range", "How much time fits in its width."],
    ],
    keywords: "live update scrolling animation",
    clip: true,
    note: "Four times normal speed",
  },
  {
    code: "V01",
    name: "Vitals",
    description: "The figures under the chart of the CPU view: peak, averages, load, temperature, fan and pressure.",
    adjustments: [
      ["Figures", "Which readings are shown."],
      ["Columns", "How many stand in a row."],
    ],
    keywords: "stats load average cpu page",
  },
  {
    code: "V02",
    name: "Core charts",
    description: "A small chart for each core in the CPU view, colored by its load now.",
    adjustments: [
      ["Columns", "How many charts stand in a row."],
      ["Thresholds", "The load at which the color changes."],
    ],
    keywords: "threads sparklines cpu page",
  },
  {
    code: "V03",
    name: "Composition",
    description: "Bars for used, free and swapped memory in the Memory view.",
    adjustments: [
      ["Parts", "Which kinds of memory are told apart."],
      ["Colors", "Which color each part has."],
    ],
    keywords: "breakdown ram memory page",
  },
  {
    code: "V04",
    name: "Traffic",
    description: "The figures under the chart of the Network view: peaks, averages and the busiest link.",
    adjustments: [
      ["Figures", "Which readings are shown."],
      ["Columns", "How many stand in a row."],
    ],
    keywords: "stats network page interface",
  },
  {
    code: "V05",
    name: "Volumes",
    description: "A bar for how full each volume is, under the chart of the Disk view.",
    adjustments: [
      ["Order", "Which volume comes first."],
      ["Warning colors", "How full a volume is when its bar changes color."],
    ],
    keywords: "disk space usage mounts disk page",
  },
  {
    code: "V06",
    name: "Space map",
    description:
      "Tiles sized by how much each folder takes, after scanning a folder with Analyze space in the Disk view.",
    adjustments: [
      ["Colors", "How folders are told apart."],
      ["Smallest tile", "When entries are put together instead."],
    ],
    keywords: "treemap disk usage allocated",
  },
  {
    code: "L01",
    name: "Process row",
    description:
      "One project, folder or program with all it runs: its count, age, CPU and memory, then network and disk.",
    adjustments: [
      ["Height", "How many rows fit without scrolling."],
      ["Columns", "Which readings a row has, and in which order."],
    ],
    keywords: "line item table entry",
    note: "The left part of the row",
  },
  {
    code: "L02",
    name: "Tier header",
    description:
      "Parts the list by how much rows take: Heavy, Busy, Light and Idle. A fainter one starts the folders and apps of a tier.",
    adjustments: [
      ["Thresholds", "How much a row must take to move up."],
      ["Weight", "How strongly the line and title stand out."],
    ],
    keywords: "section group heading divider",
  },
  {
    code: "L03",
    name: "Column title",
    description: "Names a column. Press it to sort, or point at it for what the column shows.",
    adjustments: [
      ["Explanation", "What the tooltip says."],
      ["Alignment", "Where the title stands over its values."],
    ],
    keywords: "header tooltip info",
  },
  {
    code: "L04",
    name: "Sorted column",
    description: "An arrow marks the column that sorts the list, which then has no tier headers.",
    adjustments: [
      ["Marker", "How the sorted column stands out."],
      ["Order", "Which rows come first among equals."],
    ],
    keywords: "sort arrow descending",
  },
  {
    code: "L05",
    name: "Row charts",
    description:
      "The small lines beside the CPU and memory of a row show its own past over the same time as the large charts.",
    adjustments: [
      ["Scale", "How clearly light use can be seen."],
      ["Color", "When a line is gray instead."],
    ],
    keywords: "sparkline trend history",
  },
  {
    code: "L06",
    name: "Process tree",
    description:
      "An open row shows what is in it: repository, folder, checkout, tool and helpers, joined by thin lines.",
    adjustments: [
      ["Indentation", "How far each level moves to the right."],
      ["Lines", "How strongly the branches are drawn."],
    ],
    keywords: "worktree hierarchy nested expand children",
  },
  {
    code: "L07",
    name: "List toolbar",
    description: "The counts at the top right of the process list, then find, show system processes and show details.",
    adjustments: [
      ["Counts", "What is counted."],
      ["Buttons", "Which actions stay within reach."],
    ],
    keywords: "filter search actions",
  },
  {
    code: "L08",
    name: "Find field",
    description: "Opens over the list with the magnifier or /, and finds rows by some of their letters.",
    adjustments: [
      ["Width", "How much room it takes."],
      ["Count", "How the number of matches is told."],
    ],
    keywords: "search box filter input fuzzy",
  },
  {
    code: "L09",
    name: "Found rows",
    description:
      "While finding, single processes in one flat list, with where they are and the matching letters marked.",
    adjustments: [
      ["Marks", "How matching letters stand out."],
      ["Place", "How much of the way to a process is shown."],
    ],
    keywords: "search results highlight matches",
  },
  {
    code: "L10",
    name: "Row menu",
    description: "Opens with a right click on a row, with everything that can be done to it.",
    adjustments: [
      ["Order", "Which commands come first."],
      ["Grouping", "Where the menu is divided."],
    ],
    keywords: "context menu right click",
  },
  {
    code: "L11",
    name: "Kill menu",
    description: "Opens beside the row menu and lists the signals that can be sent to the processes of a row.",
    adjustments: [
      ["Order", "Which signals come first."],
      ["Names", "How each signal is called."],
    ],
    keywords: "signals terminate force quit submenu",
  },
  {
    code: "L12",
    name: "Signal question",
    description:
      "Asks before any signal but Terminate is sent, and says to how many processes, where, and what it does.",
    adjustments: [
      ["Wording", "How the consequence is told."],
      ["Button color", "How dangerous the action looks."],
    ],
    keywords: "confirmation dialog kill confirm",
  },
  {
    code: "L13",
    name: "Group highlight",
    description: "The rows of one group light up together while the pointer is over any of them.",
    adjustments: [
      ["Strength", "How clearly the group stands out."],
      ["Fading", "How quickly it lights up."],
    ],
    keywords: "hover section background",
  },
  {
    code: "L14",
    name: "Several rows selected",
    description: "Rows chosen together with Shift or Ctrl, whose menu and details then stand for all of them.",
    adjustments: [
      ["Color", "How strongly selected rows stand out."],
      ["Joining", "Whether neighbors read as one block."],
    ],
    keywords: "multi selection multiple",
  },
  {
    code: "L15",
    name: "Activity tint",
    description: "A row turns red for a moment when processes start in it, and blue when they end.",
    adjustments: [
      ["Strength", "How many processes give it its full color."],
      ["Fading", "How long it takes to disappear."],
    ],
    keywords: "flash pulse started exited blink",
    clip: true,
  },
  {
    code: "L16",
    name: "Workload row",
    description: "A job that named itself, under the project it belongs to and over the processes it runs.",
    adjustments: [
      ["Icon", "How a workload is told from a folder."],
      ["Title", "How long titles are cut."],
    ],
    keywords: "task run annotation job",
  },
  {
    code: "D01",
    name: "Details heading",
    description:
      "The name of the selected row and its kind, at the top of the details. The (i) says what that kind means.",
    adjustments: [
      ["Cutting", "Which end of a long name is left out."],
      ["Kind", "How prominent it is."],
    ],
    keywords: "title inspector sidebar",
  },
  {
    code: "D02",
    name: "Usage tiles",
    description: "CPU and memory of the selected row with their past, under the heading of the details.",
    adjustments: [
      ["Height", "How much room the past gets."],
      ["Readings", "Which figures have a tile."],
    ],
    keywords: "cards sparkline inspector",
  },
  {
    code: "D03",
    name: "Inside",
    description: "What the selected row consists of, as a tree with ages, CPU and memory.",
    adjustments: [
      ["Folding", "Which programs are put together."],
      ["Columns", "Which readings each row has."],
    ],
    keywords: "tree children contents runs on",
  },
  {
    code: "D04",
    name: "Folded programs",
    description:
      "Programs that only started each other share a row in the details, as in +4. Its tooltip has every one of them.",
    adjustments: [
      ["Names", "Which of them are named."],
      ["Tooltip", "What is told about each."],
    ],
    keywords: "collapsed chain launcher wrapper",
  },
  {
    code: "D05",
    name: "Command box",
    description: "The command line of the selected process, with a button that copies it whole.",
    adjustments: [
      ["Length", "How many lines are shown."],
      ["Button", "When and where it appears."],
    ],
    keywords: "arguments copy",
  },
  {
    code: "D06",
    name: "Process facts",
    description: "PID, parent, user, state, transfer rates and more of one process, in two columns.",
    adjustments: [
      ["Facts", "Which are shown, and in which order."],
      ["Columns", "How they are aligned."],
    ],
    keywords: "properties metadata table",
  },
  {
    code: "D07",
    name: "Agent sessions",
    description: "The live sessions of a coding agent under its process, with their names and states.",
    adjustments: [
      ["Details", "What is told about each session."],
      ["Guesses", "How uncertain matches are marked."],
    ],
    keywords: "claude codex antigravity conversation",
  },
  {
    code: "H01",
    name: "Host tile",
    description: "One computer in All Hosts: CPU, memory, traffic and its fullest volume.",
    adjustments: [
      ["Charts", "Which readings have one."],
      ["Size", "How many tiles fit in a row."],
    ],
    keywords: "machine card server",
  },
  {
    code: "H02",
    name: "Host tile, not connected",
    description: "Takes the place of the charts when a host cannot be reached, with the reason and a button.",
    adjustments: [
      ["Reason", "How much of the error is shown."],
      ["Color", "How urgent it looks."],
    ],
    keywords: "offline failed error unreachable",
  },
  {
    code: "H03",
    name: "CPU by computer",
    description:
      "In All Hosts every computer has its own CPU column, as shares of different computers are never added up.",
    adjustments: [
      ["Width", "How narrow a column may get."],
      ["Order", "Which computer comes first."],
    ],
    keywords: "columns per host fleet",
  },
  {
    code: "H04",
    name: "Hosts",
    description: "The dialog that lists saved hosts, to change or remove them and to connect a phone.",
    adjustments: [
      ["Details", "What is told about each host."],
      ["Buttons", "Which actions each row has."],
    ],
    keywords: "manage servers dialog",
  },
  {
    code: "H05",
    name: "Add host",
    description: "The dialog that offers the hosts of the SSH config, or takes the details of another under Custom.",
    adjustments: [
      ["List", "What is told about each host."],
      ["Tabs", "Which way is offered first."],
    ],
    keywords: "new server ssh config dialog",
  },
  {
    code: "H06",
    name: "Connecting",
    description: "Fills the window while a host that was not measured before is being reached.",
    adjustments: [
      ["Wording", "What is told while waiting."],
      ["Spinner", "How large and how fast it is."],
    ],
    keywords: "loading spinner progress",
  },
  {
    code: "H07",
    name: "Host password",
    description: "Asks for the password or passphrase that SSH wants, for the computer in its title.",
    adjustments: [
      ["Wording", "How the question of SSH is shown."],
      ["Buttons", "Their names and order."],
    ],
    keywords: "prompt login passphrase",
  },
  {
    code: "H08",
    name: "Trust question",
    description: "Shows the key of a host that is not known yet, to agree to before connecting.",
    adjustments: [
      ["Key", "How the fingerprint is laid out."],
      ["Wording", "How much of the message of SSH is shown."],
    ],
    keywords: "fingerprint host key authenticity",
  },
  {
    code: "H09",
    name: "Host view, not connected",
    description: "Fills the window when a host could not be reached, with the error of SSH and what can be done.",
    adjustments: [
      ["Error", "How much of it is shown."],
      ["Buttons", "Which one is offered first."],
    ],
    keywords: "failed error offline",
  },
  {
    code: "H10",
    name: "Install question",
    description: "Says what installing SysWatch on a host puts there and what it adds.",
    adjustments: [
      ["Wording", "What is promised and what is changed."],
      ["Buttons", "Their names and order."],
    ],
    keywords: "helper copy setup dialog",
  },
  {
    code: "H11",
    name: "Connect a phone",
    description: "The dialog that hands the hosts to the phone app, here after a phone has taken them.",
    adjustments: [
      ["Steps", "What is asked at each."],
      ["Wording", "How the access is explained."],
    ],
    keywords: "pairing android sign in",
  },
  {
    code: "H12",
    name: "Phone access results",
    description: "Tells for each host whether the phone may sign in there now.",
    adjustments: [
      ["Marks", "How success and failure are told apart."],
      ["Reasons", "How much is said about each."],
    ],
    keywords: "pairing let in checklist",
  },
  {
    code: "P01",
    name: "Phone host card",
    description: "One computer on the first screen of the phone app. Press it for its processes.",
    adjustments: [
      ["Charts", "Which readings have one."],
      ["Height", "How many hosts fit on the screen."],
    ],
    keywords: "mobile tile android machine",
  },
  {
    code: "P02",
    name: "Phone host card, not connected",
    description: "Takes the place of the charts when a host cannot be reached, with the reason and what can be done.",
    adjustments: [
      ["Reason", "How much of the error is shown."],
      ["Buttons", "Which actions are offered."],
    ],
    keywords: "mobile offline failed error",
  },
  {
    code: "P03",
    name: "Phone welcome",
    description: "The first screen of the phone app while it has no hosts, with the three ways to add one.",
    adjustments: [
      ["Wording", "How the app introduces itself."],
      ["Order", "Which way comes first."],
    ],
    keywords: "mobile empty onboarding start",
  },
  {
    code: "P04",
    name: "Phone add sheet",
    description: "Rises from the bottom after pressing + on the phone, with the same three ways.",
    adjustments: [
      ["Rows", "How each way is explained."],
      ["Backdrop", "How dark the rest becomes."],
    ],
    keywords: "mobile bottom sheet new",
  },
  {
    code: "P05",
    name: "Phone computer list",
    description: "The phone screen that lists computers offering their hosts, and takes the address of one it did not find.",
    adjustments: [
      ["Wording", "How the steps are explained."],
      ["Rows", "What is told about each computer."],
    ],
    keywords: "mobile pairing discover network",
  },
  {
    code: "P06",
    name: "Phone code sheet",
    description: "Takes the code that the computer shows, before the phone gets its hosts.",
    adjustments: [
      ["Field", "How the code is typed."],
      ["Wording", "How the exchange is explained."],
    ],
    keywords: "mobile pairing pin",
  },
  {
    code: "P07",
    name: "Phone host form",
    description: "The phone screen for typing a host by hand.",
    adjustments: [
      ["Fields", "Which are asked for, and in which order."],
      ["Hints", "What an empty field says."],
    ],
    keywords: "mobile type address user port",
  },
  {
    code: "P08",
    name: "Phone meters",
    description: "CPU and memory of a computer over its processes, moving with every measurement.",
    adjustments: [
      ["Height", "How much room the past gets."],
      ["Pace", "How often a new reading arrives."],
    ],
    keywords: "mobile charts live cards animation",
    clip: true,
    note: "Four times normal speed",
  },
  {
    code: "P09",
    name: "Phone sort bar",
    description: "Chooses the order of the processes on the phone: Default, Age, CPU or Memory.",
    adjustments: [
      ["Marker", "How the chosen order stands out."],
      ["Touch area", "How easy each word is to press."],
    ],
    keywords: "mobile tabs order",
  },
  {
    code: "P10",
    name: "Phone process row",
    description: "One project, folder or program on the phone. The arrow opens it, the rest shows its details.",
    adjustments: [
      ["Height", "How easy a row is to press."],
      ["Readings", "Which figures a row has."],
    ],
    keywords: "mobile list item",
  },
  {
    code: "P11",
    name: "Phone details",
    description:
      "The screen of one row on the phone, with what is known of it. The lightning bolt opens the kill sheet.",
    adjustments: [
      ["Facts", "Which are shown, and in which order."],
      ["Buttons", "Which actions the heading has."],
    ],
    keywords: "mobile process screen facts",
  },
  {
    code: "P12",
    name: "Phone kill sheet",
    description: "Explains every signal before one is chosen for the processes of a row.",
    adjustments: [
      ["Explanations", "How much is said about each signal."],
      ["Order", "Which signals come first."],
    ],
    keywords: "mobile signals terminate",
  },
  {
    code: "P13",
    name: "Phone signal question",
    description:
      "Asks before a signal is sent from the phone, Terminate too, with what it does and to how many processes.",
    adjustments: [
      ["Wording", "How the consequence is told."],
      ["Button color", "How dangerous the action looks."],
    ],
    keywords: "mobile confirmation confirm",
  },
  {
    code: "P14",
    name: "Phone host sheet",
    description: "What can be done with a host from the phone, such as disconnecting or removing it.",
    adjustments: [
      ["Order", "Which action comes first."],
      ["Colors", "How removal stands out."],
    ],
    keywords: "mobile actions remove connect",
  },
  {
    code: "P15",
    name: "Phone trust question",
    description: "Shows the key of a host that the phone does not know yet, to agree to before connecting.",
    adjustments: [
      ["Key", "How the fingerprint is laid out."],
      ["Wording", "How the question is asked."],
    ],
    keywords: "mobile fingerprint host key",
  },
  {
    code: "P16",
    name: "Phone key sheet",
    description: "The public key of the phone, to copy to a host by hand.",
    adjustments: [
      ["Wording", "Where the key belongs."],
      ["Key", "How the long line is laid out."],
    ],
    keywords: "mobile ssh public authorized_keys",
  },
  {
    code: "P17",
    name: "Phone message",
    description: "A short note at the bottom of the phone screen, such as Copied, that goes away by itself.",
    adjustments: [
      ["Duration", "How long it stays."],
      ["Place", "Where it appears."],
    ],
    keywords: "mobile toast snackbar notification",
  },
  {
    code: "P18",
    name: "Phone app version",
    description:
      "The last tile of the phone's first screen: the installed version, a newer one once a check found it, and the button that checks and updates.",
    adjustments: [
      ["Place", "Where the version is shown."],
      ["What's new", "How much is told of a newer version."],
    ],
    keywords: "mobile update check install release",
  },
];

export function matches(entry, query, group = "") {
  if (!entry.code.startsWith(group)) return false;
  const { code, name, description, adjustments, keywords = "" } = entry;
  const text = normalize([code, groups[code[0]], name, description, ...adjustments.flat(), keywords].join(" "));
  return normalize(query)
    .split(/\s+/)
    .every((word) => text.includes(word));
}

function normalize(text) {
  return text.toLowerCase().replaceAll(/[#-]/g, " ").trim();
}
