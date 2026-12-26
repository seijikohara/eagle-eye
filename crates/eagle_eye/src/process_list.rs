//! Sorting, filtering, and grouping of the process table.

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
};

use eagle_eye_metrics::{ProcessId, ProcessSample, ProcessTraffic, ProcessUsage};

use crate::{format, resource::Resource};

/// The process ID of `launchd`, the ancestor of every other process.
const LAUNCHD: i32 = 1;

/// A column of the process table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Name,
    Cpu,
    Memory,
    Gpu,
    Network,
    Disk,
    Power,
    Pid,
    User,
    Path,
}

impl Column {
    pub const ALL: [Self; 10] = [
        Self::Name,
        Self::Cpu,
        Self::Memory,
        Self::Gpu,
        Self::Network,
        Self::Disk,
        Self::Power,
        Self::Pid,
        Self::User,
        Self::Path,
    ];

    /// The columns that measure resource use.
    pub const MEASUREMENTS: [Self; 6] = [
        Self::Cpu,
        Self::Memory,
        Self::Gpu,
        Self::Network,
        Self::Disk,
        Self::Power,
    ];

    /// Returns the header of the column. Its cells contain no percent sign.
    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU %",
            Self::Gpu => "GPU %",
            _ => self.name(),
        }
    }

    /// Returns what the column contains.
    pub fn name(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Cpu => "CPU",
            Self::Memory => "Memory",
            Self::Gpu => "GPU",
            Self::Network => "Network",
            Self::Disk => "Disk",
            Self::Power => "Power",
            Self::Pid => "PID",
            Self::User => "User",
            Self::Path => "Path",
        }
    }

    /// Returns the column that ranks processes by their use of `resource`.
    pub fn for_resource(resource: Resource) -> Self {
        match resource {
            Resource::Cpu => Self::Cpu,
            Resource::Memory => Self::Memory,
            Resource::Gpu => Self::Gpu,
            Resource::Network => Self::Network,
            Resource::Disk => Self::Disk,
            Resource::Energy => Self::Power,
        }
    }

    /// Returns the resource that the column measures.
    pub fn resource(self) -> Option<Resource> {
        Resource::ALL
            .into_iter()
            .find(|&resource| Self::for_resource(resource) == self)
    }

    /// Returns whether the column measures resource use.
    pub fn is_measurement(self) -> bool {
        self.measure().is_some()
    }

    /// Returns the order that shows the most relevant rows first.
    fn default_direction(self) -> Direction {
        if self.is_measurement() {
            Direction::Descending
        } else {
            Direction::Ascending
        }
    }

    /// Returns the function that reads the column's value. The value is `None`
    /// if macOS does not report it.
    pub fn measure(self) -> Option<fn(&ProcessSample) -> Option<f64>> {
        fn usage(process: &ProcessSample, read: fn(ProcessUsage) -> f64) -> Option<f64> {
            process.usage.map(read)
        }
        match self {
            Self::Cpu => Some(|process| usage(process, |usage| f64::from(usage.cpu_percent))),
            Self::Memory => Some(|process| usage(process, |usage| usage.memory as f64)),
            Self::Gpu => Some(|process| Some(f64::from(process.gpu))),
            Self::Network => Some(|process| process.network.map(|traffic| traffic.rate())),
            Self::Disk => Some(|process| usage(process, |usage| usage.disk_rate())),
            Self::Power => Some(|process| usage(process, |usage| f64::from(usage.watts))),
            Self::Name | Self::Pid | Self::User | Self::Path => None,
        }
    }

    /// Returns the measured value of `process`, or `None` for a column that
    /// does not measure resource use.
    pub fn value(self, process: &ProcessSample) -> Option<f64> {
        self.measure()?(process)
    }

    /// Returns the smallest value that a cell does not show as zero.
    pub fn smallest_shown_value(self) -> f64 {
        match self {
            Self::Cpu => 0.05,
            Self::Gpu => 0.000_5,
            Self::Power => 0.005,
            Self::Memory | Self::Network | Self::Disk => 0.5,
            Self::Name | Self::Pid | Self::User | Self::Path => 0.0,
        }
    }

    /// Returns the text of a cell with its unit, for use outside the table.
    pub fn text_with_unit(self, process: &ProcessSample) -> String {
        let text = self.text(process);
        match self {
            Self::Cpu | Self::Gpu if text != format::UNAVAILABLE => format!("{text}%"),
            _ => text,
        }
    }

    /// Returns the text of a table cell.
    pub fn text(self, process: &ProcessSample) -> String {
        let identity = &process.identity;
        let format: fn(f64) -> String = match self {
            Self::Name => return identity.name.clone(),
            Self::Pid => return identity.id.pid().to_string(),
            Self::User => return identity.user.to_string(),
            Self::Path => return identity.path.clone().unwrap_or_default(),
            Self::Cpu => |percent| format::process_percent(percent as f32),
            Self::Memory => |bytes| format::memory(bytes as u64),
            Self::Gpu => |share| format::process_percent(share as f32 * 100.0),
            Self::Network | Self::Disk => format::rate,
            Self::Power => |watts| format!("{watts:.2} W"),
        };
        self.value(process)
            .map_or_else(|| format::UNAVAILABLE.to_owned(), format)
    }
}

/// The direction of a sort.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Ascending,
    Descending,
}

/// The order of the process table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub column: Column,
    pub direction: Direction,
}

impl Sort {
    pub fn by(column: Column) -> Self {
        Self {
            column,
            direction: column.default_direction(),
        }
    }

    /// Returns the order after a click on the header of `column`.
    pub fn toggled(self, column: Column) -> Self {
        if self.column != column {
            return Self::by(column);
        }
        Self {
            column,
            direction: match self.direction {
                Direction::Ascending => Direction::Descending,
                Direction::Descending => Direction::Ascending,
            },
        }
    }

    fn compare(self, a: &ProcessSample, b: &ProcessSample) -> Ordering {
        let directed = |ordering: Ordering| match self.direction {
            Direction::Ascending => ordering,
            Direction::Descending => ordering.reverse(),
        };
        let pid = |process: &ProcessSample| process.identity.id.pid();
        let ordering = match self.column.measure() {
            Some(measure) => match (measure(a), measure(b)) {
                (Some(a), Some(b)) => directed(a.total_cmp(&b)),
                // Unavailable values stay at the end in both directions.
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            },
            None => directed(match self.column {
                Column::Pid => pid(a).cmp(&pid(b)),
                Column::User => a.identity.user.cmp(&b.identity.user),
                Column::Path => a.identity.path.cmp(&b.identity.path),
                _ => compare_ignoring_case(&a.identity.name, &b.identity.name),
            }),
        };
        ordering.then_with(|| pid(a).cmp(&pid(b)))
    }
}

fn compare_ignoring_case(a: &str, b: &str) -> Ordering {
    a.chars()
        .flat_map(char::to_lowercase)
        .cmp(b.chars().flat_map(char::to_lowercase))
}

/// What the process table shows.
#[derive(Clone, Debug)]
pub struct Options {
    pub sort: Sort,
    pub filter: String,
    /// Whether child processes appear below their parent.
    pub is_tree: bool,
    /// Parents whose children are hidden.
    pub collapsed: HashSet<ProcessId>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            sort: Sort::by(Column::Cpu),
            filter: String::new(),
            is_tree: false,
            collapsed: HashSet::new(),
        }
    }
}

/// One line of the process table.
#[derive(Clone, Debug)]
pub struct Row {
    /// The process. A collapsed parent carries the total use of its hidden
    /// descendants.
    pub process: ProcessSample,
    /// The hidden descendants whose use is part of `process`.
    pub hidden: Vec<ProcessId>,
    /// The nesting level in the tree.
    pub depth: usize,
    /// Whether the children are visible. `None` if the process has none.
    pub is_expanded: Option<bool>,
}

/// Arranges processes for display.
pub fn arrange(processes: &[ProcessSample], options: &Options) -> Vec<Row> {
    let filter = Filter::new(&options.filter);
    if options.is_tree {
        return Tree::new(processes, options.sort).rows(&filter, &options.collapsed);
    }
    let mut matching: Vec<_> = processes
        .iter()
        .filter(|process| filter.matches(process))
        .collect();
    matching.sort_unstable_by(|a, b| options.sort.compare(a, b));
    matching
        .into_iter()
        .map(|process| Row {
            process: process.clone(),
            hidden: Vec::new(),
            depth: 0,
            is_expanded: None,
        })
        .collect()
}

/// A case-insensitive search for a name, a user, or a process ID.
struct Filter {
    text: String,
}

impl Filter {
    fn new(text: &str) -> Self {
        Self {
            text: text.trim().to_lowercase(),
        }
    }

    fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    fn matches(&self, process: &ProcessSample) -> bool {
        let identity = &process.identity;
        self.is_empty()
            || identity.name.to_lowercase().contains(&self.text)
            || identity.user.to_lowercase().contains(&self.text)
            || identity.id.pid().to_string() == self.text
    }
}

struct Tree<'a> {
    processes: &'a [ProcessSample],
    roots: Vec<usize>,
    children: Vec<Vec<usize>>,
    /// Each process with the use of all its descendants added.
    totals: Vec<ProcessSample>,
}

impl<'a> Tree<'a> {
    fn new(processes: &'a [ProcessSample], sort: Sort) -> Self {
        let indices: HashMap<i32, usize> = processes
            .iter()
            .enumerate()
            .map(|(index, process)| (process.identity.id.pid(), index))
            .collect();
        let mut tree = Self {
            processes,
            roots: Vec::new(),
            children: vec![Vec::new(); processes.len()],
            totals: processes.to_vec(),
        };
        for (index, process) in processes.iter().enumerate() {
            // Almost every process descends from launchd, so nesting below it
            // would add a level without adding information.
            let parent = (process.parent_pid > LAUNCHD)
                .then(|| indices.get(&process.parent_pid).copied())
                .flatten()
                .filter(|&parent| parent != index);
            match parent {
                Some(parent) => tree.children[parent].push(index),
                None => tree.roots.push(index),
            }
        }
        for root in tree.roots.clone() {
            tree.add_up(root);
        }

        let Self {
            roots,
            children,
            totals,
            ..
        } = &mut tree;
        for siblings in children.iter_mut().chain([roots]) {
            siblings.sort_unstable_by(|&a, &b| sort.compare(&totals[a], &totals[b]));
        }
        tree
    }

    fn add_up(&mut self, index: usize) {
        for position in 0..self.children[index].len() {
            let child = self.children[index][position];
            self.add_up(child);
            let child = self.totals[child].clone();
            let total = &mut self.totals[index];
            total.gpu = (total.gpu + child.gpu).min(1.0);
            total.network = match (total.network, child.network) {
                (Some(total), Some(child)) => Some(ProcessTraffic {
                    receive_rate: total.receive_rate + child.receive_rate,
                    send_rate: total.send_rate + child.send_rate,
                }),
                (total, child) => total.or(child),
            };
            total.usage = match (total.usage, child.usage) {
                (Some(total), Some(child)) => Some(ProcessUsage {
                    cpu_percent: total.cpu_percent + child.cpu_percent,
                    memory: total.memory + child.memory,
                    neural_engine_memory: total.neural_engine_memory + child.neural_engine_memory,
                    disk_read_rate: total.disk_read_rate + child.disk_read_rate,
                    disk_write_rate: total.disk_write_rate + child.disk_write_rate,
                    watts: total.watts + child.watts,
                }),
                (total, child) => total.or(child),
            };
        }
    }

    fn rows(&self, filter: &Filter, collapsed: &HashSet<ProcessId>) -> Vec<Row> {
        let mut rows = Vec::with_capacity(self.processes.len());
        for &root in &self.roots {
            self.append(root, 0, filter, collapsed, &mut rows);
        }
        rows
    }

    fn collect_descendants(&self, index: usize, descendants: &mut Vec<ProcessId>) {
        for &child in &self.children[index] {
            descendants.push(self.processes[child].identity.id);
            self.collect_descendants(child, descendants);
        }
    }

    /// Appends a process and its visible descendants. Returns whether anything
    /// matched the filter.
    fn append(
        &self,
        index: usize,
        depth: usize,
        filter: &Filter,
        collapsed: &HashSet<ProcessId>,
        rows: &mut Vec<Row>,
    ) -> bool {
        let process = &self.processes[index];
        let children = &self.children[index];
        // A search looks inside collapsed parents. Otherwise it could miss the
        // process that the user is looking for.
        let is_expanded = !collapsed.contains(&process.identity.id) || !filter.is_empty();
        let position = rows.len();
        let mut hidden = Vec::new();
        if !is_expanded {
            self.collect_descendants(index, &mut hidden);
        }
        rows.push(Row {
            process: if is_expanded {
                process.clone()
            } else {
                self.totals[index].clone()
            },
            hidden,
            depth,
            is_expanded: (!children.is_empty()).then_some(is_expanded),
        });

        let mut has_match = filter.matches(process);
        if is_expanded {
            for &child in children {
                has_match |= self.append(child, depth + 1, filter, collapsed, rows);
            }
        }
        if !has_match {
            rows.truncate(position);
        }
        has_match
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::process;

    fn names(rows: &[Row]) -> Vec<(usize, &str)> {
        rows.iter()
            .map(|row| (row.depth, row.process.identity.name.as_str()))
            .collect()
    }

    fn family() -> Vec<ProcessSample> {
        vec![
            process(1, 0, "launchd", None),
            process(10, 1, "Browser", Some(5.0)),
            process(11, 10, "Browser Tab", Some(40.0)),
            process(12, 10, "Browser GPU", Some(10.0)),
            process(20, 1, "editor", Some(30.0)),
            process(30, 999, "orphan", Some(1.0)),
        ]
    }

    #[test]
    fn puts_unavailable_values_last_in_both_directions() {
        let processes = family();
        for direction in [Direction::Ascending, Direction::Descending] {
            let options = Options {
                sort: Sort {
                    column: Column::Cpu,
                    direction,
                },
                ..Options::default()
            };
            let rows = arrange(&processes, &options);
            assert_eq!(rows.last().unwrap().process.identity.name, "launchd");
        }
    }

    #[test]
    fn sorts_names_without_case() {
        let options = Options {
            sort: Sort::by(Column::Name),
            ..Options::default()
        };
        assert_eq!(
            names(&arrange(&family(), &options)),
            [
                (0, "Browser"),
                (0, "Browser GPU"),
                (0, "Browser Tab"),
                (0, "editor"),
                (0, "launchd"),
                (0, "orphan"),
            ]
        );
    }

    #[test]
    fn shows_a_dash_for_hidden_measurements() {
        let hidden = process(1, 0, "launchd", None);
        assert_eq!(Column::Cpu.text(&hidden), format::UNAVAILABLE);
        assert_eq!(Column::Gpu.text(&hidden), "0.0");
        assert_eq!(Column::Pid.text(&hidden), "1");
        let visible = process(2, 1, "zsh", Some(12.34));
        assert_eq!(Column::Cpu.text(&visible), "12.3");
        assert_eq!(Column::Cpu.text_with_unit(&visible), "12.3%");
    }

    #[test]
    fn ranks_processes_by_received_and_sent_data() {
        let mut processes = family();
        let mut transfer = |index: usize, receive_rate, send_rate| {
            processes[index].network = Some(ProcessTraffic {
                receive_rate,
                send_rate,
            });
        };
        transfer(2, 2_000.0, 0.0);
        transfer(4, 1_000.0, 1_500.0);
        processes[5].network = None;
        let options = Options {
            sort: Sort::by(Column::Network),
            ..Options::default()
        };
        let rows = arrange(&processes, &options);
        let first: Vec<_> = names(&rows).into_iter().take(2).collect();
        assert_eq!(first, [(0, "editor"), (0, "Browser Tab")]);
        let last = &rows.last().unwrap().process;
        assert_eq!(Column::Network.text(last), format::UNAVAILABLE);
    }

    #[test]
    fn the_smallest_shown_value_separates_zeros_from_low_values() {
        let text = |column: Column, value: f64| {
            let mut process = process(1, 0, "idle", Some(0.0));
            let usage = process.usage.as_mut().unwrap();
            match column {
                Column::Cpu => usage.cpu_percent = value as f32,
                Column::Gpu => process.gpu = value as f32,
                Column::Network => process.network.as_mut().unwrap().send_rate = value,
                Column::Disk => usage.disk_read_rate = value,
                Column::Power => usage.watts = value as f32,
                _ => unreachable!("{column:?} does not measure a fraction"),
            }
            column.text(&process)
        };
        let is_zero = |text: &str| !text.contains(|digit| ('1'..='9').contains(&digit));
        for column in Column::MEASUREMENTS {
            // The memory use is a whole number of bytes.
            if column != Column::Memory {
                let limit = column.smallest_shown_value();
                assert!(is_zero(&text(column, limit * 0.99)), "{column:?}");
                assert!(!is_zero(&text(column, limit * 1.01)), "{column:?}");
            }
        }
    }

    #[test]
    fn a_second_click_reverses_the_order() {
        let sort = Sort::by(Column::Cpu);
        assert_eq!(sort.direction, Direction::Descending);
        assert_eq!(sort.toggled(Column::Cpu).direction, Direction::Ascending);
        assert_eq!(sort.toggled(Column::Name), Sort::by(Column::Name));
    }

    #[test]
    fn filters_by_name_user_or_exact_pid() {
        let find = |text: &str| {
            let options = Options {
                filter: text.to_owned(),
                ..Options::default()
            };
            arrange(&family(), &options).len()
        };
        assert_eq!(find("BROWSER"), 3);
        assert_eq!(find(" 20 "), 1);
        assert_eq!(find("2"), 0);
        assert_eq!(find("user"), 6);
    }

    #[test]
    fn ranks_parents_by_the_use_of_their_descendants() {
        let options = Options {
            is_tree: true,
            ..Options::default()
        };
        assert_eq!(
            names(&arrange(&family(), &options)),
            [
                (0, "Browser"),
                (1, "Browser Tab"),
                (1, "Browser GPU"),
                (0, "editor"),
                (0, "orphan"),
                (0, "launchd"),
            ]
        );
    }

    #[test]
    fn a_collapsed_parent_shows_the_total() {
        let processes = family();
        let options = Options {
            is_tree: true,
            collapsed: HashSet::from([processes[1].identity.id]),
            ..Options::default()
        };
        let rows = arrange(&processes, &options);
        assert_eq!(rows[0].process.usage.unwrap().cpu_percent, 55.0);
        assert_eq!(rows[0].is_expanded, Some(false));
        let shown: usize = rows.iter().map(|row| 1 + row.hidden.len()).sum();
        assert_eq!(shown, processes.len());
        assert!(rows[1].hidden.is_empty());
        assert_eq!(rows[1].process.identity.name, "editor");
        assert_eq!(rows[1].is_expanded, None);
    }

    #[test]
    fn a_search_keeps_ancestors_and_opens_collapsed_parents() {
        let processes = family();
        let options = Options {
            is_tree: true,
            filter: "tab".to_owned(),
            collapsed: HashSet::from([processes[1].identity.id]),
            ..Options::default()
        };
        assert_eq!(
            names(&arrange(&processes, &options)),
            [(0, "Browser"), (1, "Browser Tab")]
        );
    }
}
