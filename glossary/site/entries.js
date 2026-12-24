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
      ["Order", "All Hosts comes first, then Overview; the view used most could lead."],
      ["Labels", "Icons with names, and icons alone in a narrow window; it could always be icons."],
    ],
    keywords: "tabs navigation menu bar title bar",
  },
  {
    code: "W02",
    name: "Computer menu",
    description: "Opens from the name of the computer in the toolbar and lists All Hosts, this computer and every saved host.",
    adjustments: [
      ["Grouping", "Computers first, commands under a line; commands could move to a menu of their own."],
      ["Status", "Names only; each host could say whether it is connected."],
    ],
    keywords: "host picker switcher dropdown",
  },
  {
    code: "W03",
    name: "SysWatch’s own usage",
    description: "The CPU and memory that SysWatch and its helpers use, at the right of the toolbar beside the uptime.",
    adjustments: [
      ["Readings", "CPU and memory of SysWatch itself; it could show just CPU."],
      ["Place", "Always in the toolbar; it could move into Settings."],
    ],
    keywords: "self usage readout",
  },
  {
    code: "W04",
    name: "Looking Back bar",
    description:
      "Stays under the toolbar while the window shows a past moment, with its time, arrows to step and the way back.",
    adjustments: [
      ["Strength", "A pale blue strip; a stronger color would say louder that this is not now."],
      ["Place", "Directly under the toolbar; it could stay at the bottom of the window."],
    ],
    keywords: "history time travel past banner",
  },
  {
    code: "W05",
    name: "Host bar",
    description:
      "Names another computer over its views, with its system and uptime and the buttons to leave it.",
    adjustments: [
      ["Details", "System and uptime after the name; it could add the address."],
      ["Buttons", "Three with names; the rarer ones could move into a menu."],
    ],
    keywords: "remote header connection",
  },
  {
    code: "W06",
    name: "Connection notice",
    description:
      "A strip across the window when a host is lost while its last readings stay. Its tooltip has the error of SSH.",
    adjustments: [
      ["Place", "A strip across the whole window; it could be a small mark beside the name of the host."],
      ["Error", "Only in the tooltip; the first line could stand in the strip."],
    ],
    keywords: "banner warning disconnected offline error",
  },
  {
    code: "W07",
    name: "Settings",
    description: "The dialog for the theme, how charts are drawn, and how much of the past is kept.",
    adjustments: [
      ["Choices", "Fixed steps to press; the times could be typed instead."],
      ["Order", "Looks first, then the history; the history could come first."],
    ],
    keywords: "preferences options dialog",
  },
  {
    code: "W08",
    name: "Keyboard shortcuts",
    description: "The list of every key, over the window after pressing ? or the keyboard button.",
    adjustments: [
      ["Layout", "One list; it could be two side by side, so that nothing scrolls."],
      ["Order", "Views first, then rows; it could start with the keys for the list."],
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
      ["Chart height", "About a quarter of the card; it could take more and push the cores down."],
      ["Footer", "Power, temperature and pressure; it could drop what this computer cannot measure."],
    ],
    keywords: "processor load panel",
  },
  {
    code: "C02",
    name: "Memory card",
    description: "Memory in use over the last minutes, with a bar for its share and what is free and swapped.",
    adjustments: [
      ["Main figure", "Memory in use with the total beside it; it could be the percentage."],
      ["Footer", "Free and swap; it could add the cache."],
    ],
    keywords: "RAM panel",
  },
  {
    code: "C03",
    name: "Network card",
    description: "Download above the line and upload below it, with the peaks and the number of links.",
    adjustments: [
      ["Direction", "Download above the line, upload below; they could be two lines from one baseline."],
      ["Footer", "Peaks and links; it could name the busiest process."],
    ],
    keywords: "traffic bandwidth panel mirrored",
  },
  {
    code: "C04",
    name: "Disk card",
    description: "Reads above the line and writes below it, with a bar for how full each volume is.",
    adjustments: [
      ["Direction", "Reads above the line, writes below; they could be two charts."],
      ["Volumes", "One bar for each; it could show only the fullest."],
    ],
    keywords: "storage drive panel",
  },
  {
    code: "C05",
    name: "Core bars",
    description: "One bar for each thread in the CPU card, blue below 80%, amber from there and red from 95%.",
    adjustments: [
      ["Order", "By thread number; the busiest could come first."],
      ["Height", "Low bars under the chart; they could take the room of the chart."],
    ],
    keywords: "threads equalizer",
  },
  {
    code: "C06",
    name: "Chart guide",
    description:
      "Follows the pointer over a chart and marks the same moment, with its time and reading, on every other one.",
    adjustments: [
      ["Marks", "A line with a dot on the chart; it could be the line alone."],
      ["Reading", "Above the chart at its left; it could follow the pointer."],
    ],
    keywords: "hover crosshair cursor scrubber",
  },
  {
    code: "C07",
    name: "Bar charts",
    description:
      "How the large charts look when Settings chose bars instead of lines. The newest bar keeps a cap at its highest reading.",
    adjustments: [
      ["Width", "Thin bars close together; they could be fewer and wider."],
      ["Latest bar", "Stands out with a cap; it could look like the others."],
    ],
    keywords: "histogram columns",
  },
  {
    code: "C08",
    name: "Moving charts",
    description: "Every chart advances to the left as readings arrive, with the newest at its right edge.",
    adjustments: [
      ["Pace", "A step for each reading; it could glide between them."],
      ["Range", "Eight minutes in this example; it could be shorter and show more detail."],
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
      ["Figures", "Eight, all of the same size; peak and average could be larger."],
      ["Columns", "Four in a row; they could be one line across the card."],
    ],
    keywords: "stats load average cpu page",
  },
  {
    code: "V02",
    name: "Core charts",
    description: "A small chart for each core in the CPU view, colored by its load now.",
    adjustments: [
      ["Order", "By core number; the busiest could come first."],
      ["Columns", "Three in this narrow window; it could be four smaller ones."],
    ],
    keywords: "threads sparklines cpu page",
  },
  {
    code: "V03",
    name: "Composition",
    description: "Bars for used, free and swapped memory in the Memory view.",
    adjustments: [
      ["Shape", "A bar for each part; it could be one bar divided into parts."],
      ["Parts", "Used, free and swap; it could tell the cache apart."],
    ],
    keywords: "breakdown ram memory page",
  },
  {
    code: "V04",
    name: "Traffic",
    description: "The figures under the chart of the Network view: peaks, averages and the busiest link.",
    adjustments: [
      ["Figures", "Peaks, averages and links; it could add the total since the start."],
      ["Columns", "Four in a row; download and upload could stand in two columns."],
    ],
    keywords: "stats network page interface",
  },
  {
    code: "V05",
    name: "Volumes",
    description: "A bar for how full each volume is, under the chart of the Disk view.",
    adjustments: [
      ["Scale", "Every bar has the full width; its length could follow the size of the volume."],
      ["Figure", "Used of total; it could be what is left."],
    ],
    keywords: "disk space usage mounts disk page",
  },
  {
    code: "V06",
    name: "Space map",
    description:
      "Tiles sized by how much each folder takes, after scanning a folder with Analyze space in the Disk view.",
    adjustments: [
      ["Colors", "A color of its own for each folder; it could follow size or age."],
      ["Small folders", "Shown as tiles without a name; they could be put together as Other."],
    ],
    keywords: "treemap disk usage allocated",
  },
  {
    code: "L01",
    name: "Process row",
    description:
      "One project, folder or program with all it runs: its count, age, CPU and memory, then network and disk.",
    adjustments: [
      ["Height", "One low line; a taller row would be easier to press."],
      ["Columns", "Every reading at once; it could show only CPU and memory in a narrow window."],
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
      ["Look", "A small title in a thin line; it could be a filled band."],
      ["Tiers", "Four by load; it could be two, such as Active and Idle."],
    ],
    keywords: "section group heading divider",
  },
  {
    code: "L03",
    name: "Column title",
    description: "Names a column. Press it to sort, or point at it for what the column shows.",
    adjustments: [
      ["Alignment", "At the right, over the numbers; it could start at the left of its column."],
      ["Explanation", "After pointing at the title; it could wait for a press on the (i)."],
    ],
    keywords: "header tooltip info",
  },
  {
    code: "L04",
    name: "Sorted column",
    description: "An arrow marks the column that sorts the list, which then has no tier headers.",
    adjustments: [
      ["Marker", "An arrow before the title; the whole column could be tinted."],
      ["Headers", "The tiers go away while a column sorts; they could stay."],
    ],
    keywords: "sort arrow descending",
  },
  {
    code: "L05",
    name: "Row charts",
    description:
      "The small lines beside the CPU and memory of a row show its own past over the same time as the large charts.",
    adjustments: [
      ["Place", "At the right of each figure; it could lie behind the figure."],
      ["Detail", "A line with a filled ground; it could be the line alone."],
    ],
    keywords: "sparkline trend history",
  },
  {
    code: "L06",
    name: "Process tree",
    description:
      "An open row shows what is in it: repository, folder, checkout, tool and helpers, joined by thin lines.",
    adjustments: [
      ["Indentation", "One icon for each level; it could be half as much, so that long names fit."],
      ["Lines", "Thin lines join the levels; indentation alone could do."],
    ],
    keywords: "worktree hierarchy nested expand children",
  },
  {
    code: "L07",
    name: "List toolbar",
    description: "The counts at the top right of the process list, then find, show system processes and show details.",
    adjustments: [
      ["Counts", "Groups and processes; it could show only what is hidden."],
      ["Buttons", "Icons alone; they could have names in a wide window."],
    ],
    keywords: "filter search actions",
  },
  {
    code: "L08",
    name: "Find field",
    description: "Opens over the list with the magnifier or /, and finds rows by some of their letters.",
    adjustments: [
      ["Place", "At the right, beside the count; it could take the full width of the list."],
      ["Opening", "Only when asked for; the field could always be there."],
    ],
    keywords: "search box filter input fuzzy",
  },
  {
    code: "L09",
    name: "Found rows",
    description:
      "While finding, single processes in one flat list, with where they are and the matching letters marked.",
    adjustments: [
      ["Order", "As they were in the list; the best match could come first."],
      ["Place", "A shortened path before the name; it could follow the name in gray."],
    ],
    keywords: "search results highlight matches",
  },
  {
    code: "L10",
    name: "Row menu",
    description: "Opens with a right click on a row, with everything that can be done to it.",
    adjustments: [
      ["Order", "Kill comes first; it could be last, away from a careless press."],
      ["Copying", "Three commands; they could be one that opens a menu."],
    ],
    keywords: "context menu right click",
  },
  {
    code: "L11",
    name: "Kill menu",
    description: "Opens beside the row menu and lists the signals that can be sent to the processes of a row.",
    adjustments: [
      ["Signals", "Ten, divided by what they do; the rare ones could sit behind More."],
      ["Names", "A plain name with the signal beside it; the signal could be in a tooltip."],
    ],
    keywords: "signals terminate force quit submenu",
  },
  {
    code: "L12",
    name: "Signal question",
    description:
      "Asks before any signal but Terminate is sent, and says to how many processes, where, and what it does.",
    adjustments: [
      ["Processes", "Their number and group; it could list the names."],
      ["Preset", "The red button is first at hand; Cancel could be instead."],
    ],
    keywords: "confirmation dialog kill confirm",
  },
  {
    code: "L13",
    name: "Group highlight",
    description: "The rows of one group light up together while the pointer is over any of them.",
    adjustments: [
      ["Strength", "A faint light over the group; it could be a line around it."],
      ["Reach", "The whole group under the pointer; it could be the row alone."],
    ],
    keywords: "hover section background",
  },
  {
    code: "L14",
    name: "Several rows selected",
    description: "Rows chosen together with Shift or Ctrl, whose menu and details then stand for all of them.",
    adjustments: [
      ["Joining", "Neighbors read as one block; each row could stand by itself."],
      ["Count", "In the menu alone; it could also stand over the list."],
    ],
    keywords: "multi selection multiple",
  },
  {
    code: "L15",
    name: "Activity tint",
    description: "A row turns red for a moment when processes start in it, and blue when they end.",
    adjustments: [
      ["Strength", "A faint tint across the row; it could be a dot before the name."],
      ["Colors", "Red for a start, blue for an end; both could be one color."],
    ],
    keywords: "flash pulse started exited blink",
    clip: true,
  },
  {
    code: "L16",
    name: "Workload row",
    description: "A job that named itself, under the project it belongs to and over the processes it runs.",
    adjustments: [
      ["Icon", "A checklist; it could follow the kind of job, such as a test or a build."],
      ["Place", "Under its project; workloads could have a list of their own."],
    ],
    keywords: "task run annotation job",
  },
  {
    code: "D01",
    name: "Details heading",
    description:
      "The name of the selected row and its kind, at the top of the details. The (i) says what that kind means.",
    adjustments: [
      ["Kind", "At the right with an (i); it could stand under the name."],
      ["Name", "The end of a path; it could be the whole path on two lines."],
    ],
    keywords: "title inspector sidebar",
  },
  {
    code: "D02",
    name: "Usage tiles",
    description: "CPU and memory of the selected row with their past, under the heading of the details.",
    adjustments: [
      ["Height", "Low charts under the figures; they could be as tall as in the cards."],
      ["Readings", "CPU and memory; network and disk could have tiles too."],
    ],
    keywords: "cards sparkline inspector",
  },
  {
    code: "D03",
    name: "Inside",
    description: "What the selected row consists of, as a tree with ages, CPU and memory.",
    adjustments: [
      ["Folding", "The first levels are open; it could start closed."],
      ["Columns", "Age, CPU and memory; it could add the number of processes."],
    ],
    keywords: "tree children contents runs on",
  },
  {
    code: "D04",
    name: "Folded programs",
    description:
      "Programs that only started each other share a row in the details, as in +4. Its tooltip has every one of them.",
    adjustments: [
      ["Name", "A number and the last program; it could show the first and the last."],
      ["Figures", "For each program in the tooltip; it could add the sum."],
    ],
    keywords: "collapsed chain launcher wrapper",
  },
  {
    code: "D05",
    name: "Command box",
    description: "The command line of the selected process, with a button that copies it whole.",
    adjustments: [
      ["Length", "Grows with the command; it could stay one line that scrolls."],
      ["Button", "Always there; it could appear while the pointer is over the box."],
    ],
    keywords: "arguments copy",
  },
  {
    code: "D06",
    name: "Process facts",
    description: "PID, parent, user, state, transfer rates and more of one process, in two columns.",
    adjustments: [
      ["Columns", "Two, each with names and values; it could be one that is easier to scan."],
      ["Order", "Who runs it first, then what it uses; the use could lead."],
    ],
    keywords: "properties metadata table",
  },
  {
    code: "D07",
    name: "Agent sessions",
    description: "The live sessions of a coding agent under its process, with their names and states.",
    adjustments: [
      ["Order", "What works now comes first; it could be the newest."],
      ["Details", "Title, ID, then state; the ID could move to a tooltip."],
    ],
    keywords: "claude codex antigravity conversation",
  },
  {
    code: "H01",
    name: "Host tile",
    description: "One computer in All Hosts: CPU, memory, traffic and its fullest volume.",
    adjustments: [
      ["Charts", "CPU, memory and network; it could be figures alone, so that more tiles fit."],
      ["Disk", "Only the fullest volume; it could show all of them."],
    ],
    keywords: "machine card server",
  },
  {
    code: "H02",
    name: "Host tile, not connected",
    description: "Takes the place of the charts when a host cannot be reached, with the reason and a button.",
    adjustments: [
      ["Size", "As large as a connected one; it could be a single line."],
      ["Reason", "The whole message of SSH; it could be shortened, with the rest in a tooltip."],
    ],
    keywords: "offline failed error unreachable",
  },
  {
    code: "H03",
    name: "CPU by computer",
    description:
      "In All Hosts every computer has its own CPU column, as shares of different computers are never added up.",
    adjustments: [
      ["Width", "Follows the name of the computer; all could be equally narrow."],
      ["Empty cells", "Left blank; they could have a dash."],
    ],
    keywords: "columns per host fleet",
  },
  {
    code: "H04",
    name: "Hosts",
    description: "The dialog that lists saved hosts, to change or remove them and to connect a phone.",
    adjustments: [
      ["Details", "Where each host came from; it could say when it was last reached."],
      ["Buttons", "Icons on every row; they could appear while the pointer is over it."],
    ],
    keywords: "manage servers dialog",
  },
  {
    code: "H05",
    name: "Add host",
    description: "The dialog that offers the hosts of the SSH config, or takes the details of another under Custom.",
    adjustments: [
      ["First tab", "The SSH config; it could be Custom while the config is empty."],
      ["Rows", "Name and address in one line; the address could stand under the name."],
    ],
    keywords: "new server ssh config dialog",
  },
  {
    code: "H06",
    name: "Connecting",
    description: "Fills the window while a host that was not measured before is being reached.",
    adjustments: [
      ["Place", "Alone in the middle; the empty cards could stand behind it."],
      ["Progress", "A spinner; it could tell what is being done."],
    ],
    keywords: "loading spinner progress",
  },
  {
    code: "H07",
    name: "Host password",
    description: "Asks for the password or passphrase that SSH wants, for the computer in its title.",
    adjustments: [
      ["Question", "The words of SSH; it could name the user and host separately."],
      ["Keeping", "Asked every time it is needed; it could offer to remember."],
    ],
    keywords: "prompt login passphrase",
  },
  {
    code: "H08",
    name: "Trust question",
    description: "Shows the key of a host that is not known yet, to agree to before connecting.",
    adjustments: [
      ["Key", "Within the message of SSH; it could stand by itself, in larger letters."],
      ["Preset", "Trusting is the strong button; Cancel could be."],
    ],
    keywords: "fingerprint host key authenticity",
  },
  {
    code: "H09",
    name: "Host view, not connected",
    description: "Fills the window when a host could not be reached, with the error of SSH and what can be done.",
    adjustments: [
      ["Error", "In a box under the title; it could be folded away."],
      ["First button", "Connect; it could be the one that shows this computer."],
    ],
    keywords: "failed error offline",
  },
  {
    code: "H10",
    name: "Install question",
    description: "Says what installing SysWatch on a host puts there and what it adds.",
    adjustments: [
      ["Text", "Two paragraphs; it could be a short list of what is gained."],
      ["Preset", "Install is the strong button; both could look alike."],
    ],
    keywords: "helper copy setup dialog",
  },
  {
    code: "H11",
    name: "Connect a phone",
    description: "The dialog that hands the hosts to the phone app, here after a phone has taken them.",
    adjustments: [
      ["Text", "What the key may do, in one paragraph; it could be a list."],
      ["Preset", "Letting it sign in is the strong button; both could look alike."],
    ],
    keywords: "pairing android sign in",
  },
  {
    code: "H12",
    name: "Phone access results",
    description: "Tells for each host whether the phone may sign in there now.",
    adjustments: [
      ["Order", "As the hosts are saved; failures could come first."],
      ["Reasons", "Under each name; only failures could have one."],
    ],
    keywords: "pairing let in checklist",
  },
  {
    code: "P01",
    name: "Phone host card",
    description: "One computer on the first screen of the phone app. Press it for its processes.",
    adjustments: [
      ["Charts", "CPU, memory and network; it could be figures alone, so that more hosts fit."],
      ["Disk", "Only the fullest volume; it could be left out."],
    ],
    keywords: "mobile tile android machine",
  },
  {
    code: "P02",
    name: "Phone host card, not connected",
    description: "Takes the place of the charts when a host cannot be reached, with the reason and what can be done.",
    adjustments: [
      ["Buttons", "One under the other, in full width; they could share a line."],
      ["Reason", "The whole message; it could be shortened."],
    ],
    keywords: "mobile offline failed error",
  },
  {
    code: "P03",
    name: "Phone welcome",
    description: "The first screen of the phone app while it has no hosts, with the three ways to add one.",
    adjustments: [
      ["Order", "From your computer comes first; it could be typing a host."],
      ["Rows", "A title and what it does; the title alone could do."],
    ],
    keywords: "mobile empty onboarding start",
  },
  {
    code: "P04",
    name: "Phone add sheet",
    description: "Rises from the bottom after pressing + on the phone, with the same three ways.",
    adjustments: [
      ["Height", "As tall as its rows; it could fill the screen."],
      ["Cancel", "A button under the rows; swiping down alone could do."],
    ],
    keywords: "mobile bottom sheet new",
  },
  {
    code: "P05",
    name: "Phone computer list",
    description: "The phone screen that lists computers offering their hosts, and takes the address of one it did not find.",
    adjustments: [
      ["Steps", "A paragraph above the list; it could be numbered steps with pictures."],
      ["Address", "Typed under the list; it could sit behind a button."],
    ],
    keywords: "mobile pairing discover network",
  },
  {
    code: "P06",
    name: "Phone code sheet",
    description: "Takes the code that the computer shows, before the phone gets its hosts.",
    adjustments: [
      ["Field", "One for the whole code; it could be a box for each letter."],
      ["Text", "What is exchanged, under the button; it could sit behind an (i)."],
    ],
    keywords: "mobile pairing pin",
  },
  {
    code: "P07",
    name: "Phone host form",
    description: "The phone screen for typing a host by hand.",
    adjustments: [
      ["Fields", "Host, user, port and name; port and name could be folded away."],
      ["Hints", "Inside the empty fields; they could stand under them."],
    ],
    keywords: "mobile type address user port",
  },
  {
    code: "P08",
    name: "Phone meters",
    description: "CPU and memory of a computer over its processes, moving with every measurement.",
    adjustments: [
      ["Height", "Low charts side by side; they could be taller, one under the other."],
      ["Readings", "CPU and memory; network could join them."],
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
      ["Marker", "Blue letters; it could be a line under the word."],
      ["Order", "Default and Age at the left, readings over their columns; all could stand together."],
    ],
    keywords: "mobile tabs order",
  },
  {
    code: "P10",
    name: "Phone process row",
    description: "One project, folder or program on the phone. The arrow opens it, the rest shows its details.",
    adjustments: [
      ["Height", "Room for a finger; it could be lower, so that more rows fit."],
      ["Arrow", "Opens the row at the left; it could stand at the right."],
    ],
    keywords: "mobile list item",
  },
  {
    code: "P11",
    name: "Phone details",
    description:
      "The screen of one row on the phone, with what is known of it. The lightning bolt opens the kill sheet.",
    adjustments: [
      ["Facts", "One in each line; they could stand in two columns."],
      ["Buttons", "Icons in the heading; they could have names at the bottom, near the thumb."],
    ],
    keywords: "mobile process screen facts",
  },
  {
    code: "P12",
    name: "Phone kill sheet",
    description: "Explains every signal before one is chosen for the processes of a row.",
    adjustments: [
      ["Explanations", "Two or three lines for each signal; they could open with a press."],
      ["Signals", "All of them in one list; it could start with Terminate and Force Quit alone."],
    ],
    keywords: "mobile signals terminate",
  },
  {
    code: "P13",
    name: "Phone signal question",
    description:
      "Asks before a signal is sent from the phone, Terminate too, with what it does and to how many processes.",
    adjustments: [
      ["Buttons", "The red one stands above Cancel; they could change places."],
      ["Processes", "Their number and group; it could list the names."],
    ],
    keywords: "mobile confirmation confirm",
  },
  {
    code: "P14",
    name: "Phone host sheet",
    description: "What can be done with a host from the phone, such as disconnecting or removing it.",
    adjustments: [
      ["Order", "Remove comes right before Cancel; it could stand apart, away from a careless press."],
      ["Details", "Address and state; it could say when the host was last reached."],
    ],
    keywords: "mobile actions remove connect",
  },
  {
    code: "P15",
    name: "Phone trust question",
    description: "Shows the key of a host that the phone does not know yet, to agree to before connecting.",
    adjustments: [
      ["Key", "Within the text; it could stand by itself, in larger letters."],
      ["Preset", "Trust is the strong button; Cancel could be."],
    ],
    keywords: "mobile fingerprint host key",
  },
  {
    code: "P16",
    name: "Phone key sheet",
    description: "The public key of the phone, to copy to a host by hand.",
    adjustments: [
      ["Key", "Wrapped over several lines; it could be one line that scrolls."],
      ["Sharing", "Copied by hand; it could also open the share menu."],
    ],
    keywords: "mobile ssh public authorized_keys",
  },
  {
    code: "P17",
    name: "Phone message",
    description: "A short note at the bottom of the phone screen, such as Copied, that goes away by itself.",
    adjustments: [
      ["Place", "At the bottom, over the content; it could be at the top."],
      ["Width", "As wide as the screen; it could be as wide as its words."],
    ],
    keywords: "mobile toast snackbar notification",
  },
  {
    code: "P18",
    name: "Phone app version",
    description:
      "The last tile of the phone's first screen: the installed version, a newer one once a check found it, and the button that checks and updates.",
    adjustments: [
      ["Place", "The last tile of the first screen; it could sit behind a menu."],
      ["What's new", "Listed in the tile; it could open with a press."],
    ],
    keywords: "mobile update check install release",
  },
];
