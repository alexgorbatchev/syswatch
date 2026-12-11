//! Independently decodable blocks of samples. Each process identity appears
//! once per block, or again when that PID changes identity.
use crate::collect::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ProcIdentity {
    pid: u32,
    ppid: u32,
    user: String,
    scope: ProcessScope,
    name: String,
    cmd: String,
    start_time: Option<SystemTime>,
    exe: Option<String>,
    cwd: Option<String>,
    project: Option<ProjectIdentity>,
    docker_container: Option<String>,
}

impl ProcIdentity {
    fn matches(&self, p: &ProcTick) -> bool {
        self.ppid == p.ppid
            && self.start_time == p.start_time
            && self.name == p.name
            && self.scope == p.scope
            && self.user == p.user
            && self.cmd == p.cmd
            && self.exe == p.exe
            && self.cwd == p.cwd
            && self.project == p.project
            && self.docker_container == p.docker_container
    }

    fn from_proc(p: &ProcTick) -> Self {
        Self {
            pid: p.pid,
            ppid: p.ppid,
            user: p.user.clone(),
            scope: p.scope,
            name: p.name.clone(),
            cmd: p.cmd.clone(),
            start_time: p.start_time,
            exe: p.exe.clone(),
            cwd: p.cwd.clone(),
            project: p.project.clone(),
            docker_container: p.docker_container.clone(),
        }
    }
}

/// Everything about a process that can change tick to tick.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Reading {
    program: usize,
    cpu_pct: f32,
    mem_rss: u64,
    mem_virt: u64,
    threads: Option<u32>,
    state: char,
    io_read_rate: f64,
    io_write_rate: f64,
    net_rx_rate: Option<f64>,
    net_tx_rate: Option<f64>,
    gpu_pct: Option<f32>,
    gpu_mem_bytes: Option<u64>,
    mem_footprint: Option<u64>,
    mem_pss: Option<u64>,
    mem_private: Option<u64>,
    mem_shared: Option<u64>,
    mem_swap: Option<u64>,
    mem_peak: Option<u64>,
    power_w: Option<f32>,
}

impl Reading {
    fn from_proc(p: &ProcTick, program: usize) -> Self {
        Self {
            program,
            cpu_pct: p.cpu_pct,
            mem_rss: p.mem_rss,
            mem_virt: p.mem_virt,
            threads: p.threads,
            state: p.state,
            io_read_rate: p.io_read_rate,
            io_write_rate: p.io_write_rate,
            net_rx_rate: p.net_rx_rate,
            net_tx_rate: p.net_tx_rate,
            gpu_pct: p.gpu_pct,
            gpu_mem_bytes: p.gpu_mem_bytes,
            mem_footprint: p.mem_footprint,
            mem_pss: p.mem_pss,
            mem_private: p.mem_private,
            mem_shared: p.mem_shared,
            mem_swap: p.mem_swap,
            mem_peak: p.mem_peak,
            power_w: p.power_w,
        }
    }

    /// Rebuild a full `ProcTick` by pairing this tick's volatile data
    /// with the identity carried (or previously recorded) for its pid.
    fn into_proc(self, identity: &ProcIdentity) -> ProcTick {
        ProcTick {
            pid: identity.pid,
            ppid: identity.ppid,
            user: identity.user.clone(),
            scope: identity.scope,
            name: identity.name.clone(),
            cmd: identity.cmd.clone(),
            exe: identity.exe.clone(),
            cwd: identity.cwd.clone(),
            project: identity.project.clone(),
            docker_container: identity.docker_container.clone(),
            cpu_pct: self.cpu_pct,
            mem_rss: self.mem_rss,
            mem_virt: self.mem_virt,
            threads: self.threads,
            state: self.state,
            start_time: identity.start_time,
            io_read_rate: self.io_read_rate,
            io_write_rate: self.io_write_rate,
            net_rx_rate: self.net_rx_rate,
            net_tx_rate: self.net_tx_rate,
            gpu_pct: self.gpu_pct,
            gpu_mem_bytes: self.gpu_mem_bytes,
            mem_footprint: self.mem_footprint,
            mem_pss: self.mem_pss,
            mem_private: self.mem_private,
            mem_shared: self.mem_shared,
            mem_swap: self.mem_swap,
            mem_peak: self.mem_peak,
            power_w: self.power_w,
        }
    }
}

fn without_processes(snap: &Snapshot) -> Snapshot {
    Snapshot {
        t: snap.t,
        host: snap.host.clone(),
        cpu: snap.cpu.clone(),
        mem: snap.mem.clone(),
        disks: snap.disks.clone(),
        disk_io: snap.disk_io.clone(),
        net: snap.net.clone(),
        procs: Vec::new(),
        gpus: snap.gpus.clone(),
        power: snap.power.clone(),
        services: snap.services.clone(),
        net_rates_estimated: snap.net_rates_estimated,
        pressure: snap.pressure,
        containers: snap.containers.clone(),
        workloads: snap.workloads.clone(),
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Batch {
    programs: Vec<ProcIdentity>,
    samples: Vec<Vec<u8>>,
}

impl Batch {
    pub fn push(&mut self, snap: &Snapshot, latest: &mut HashMap<u32, usize>) -> Option<usize> {
        let machine = without_processes(snap);
        let slot = self.samples.len();
        let mut bytes = postcard::to_stdvec(&machine).ok()?;
        let rows: Vec<_> = snap
            .procs
            .iter()
            .map(|p| {
                let index = latest
                    .get(&p.pid)
                    .copied()
                    .filter(|&i| self.programs[i].matches(p))
                    .unwrap_or_else(|| {
                        let i = self.programs.len();
                        self.programs.push(ProcIdentity::from_proc(p));
                        latest.insert(p.pid, i);
                        i
                    });
                Reading::from_proc(p, index)
            })
            .collect();
        bytes = postcard::to_extend(&rows, bytes).ok()?;
        self.samples.push(bytes);
        Some(slot)
    }

    pub fn show(&self, slot: usize) -> Option<Snapshot> {
        let (mut snap, tail): (Snapshot, _) =
            postcard::take_from_bytes(self.samples.get(slot)?).ok()?;
        let rows: Vec<Reading> = postcard::from_bytes(tail).ok()?;
        snap.procs = rows
            .into_iter()
            .map(|row| {
                let identity = self.programs.get(row.program)?;
                Some(row.into_proc(identity))
            })
            .collect::<Option<_>>()?;
        Some(snap)
    }

    pub fn seal(self) -> Block {
        let encoded = postcard::to_stdvec(&self).ok().and_then(|bytes| {
            let raw_len = bytes.len();
            Some(Block::Compressed {
                bytes: zstd::bulk::compress(&bytes, 3).ok()?.into_boxed_slice(),
                raw_len,
            })
        });
        encoded.unwrap_or(Block::Plain(self))
    }
}

pub(super) enum Block {
    Compressed { bytes: Box<[u8]>, raw_len: usize },
    Plain(Batch),
}

impl Block {
    pub fn read(&self, slot: usize) -> Option<Snapshot> {
        match self {
            Self::Compressed { bytes, raw_len } => {
                let bytes = zstd::bulk::decompress(bytes, *raw_len).ok()?;
                postcard::from_bytes::<Batch>(&bytes).ok()?.show(slot)
            }
            Self::Plain(batch) => batch.show(slot),
        }
    }

    pub fn sizes(&self) -> Option<(usize, usize)> {
        match self {
            Self::Compressed { bytes, raw_len } => Some((bytes.len(), *raw_len)),
            Self::Plain(_) => None,
        }
    }
}
