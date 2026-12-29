//! Load and temperature of the graphics card.

use std::time::Instant;
use windows::Wdk::Graphics::Direct3D::*;

/// The main graphics card, read through the kernel so no graphics driver is loaded here.
pub struct Gpu {
    adapter: D3DKMT_ADAPTERINFO,
    /// How long each engine has worked since the PC started.
    nodes: Vec<i64>,
    asked: Option<Instant>,
    turn: usize,
}

impl Gpu {
    pub fn find() -> Option<Self> {
        let mut adapters = [D3DKMT_ADAPTERINFO::default(); 16];
        let mut list = D3DKMT_ENUMADAPTERS2 { NumAdapters: 16, pAdapters: adapters.as_mut_ptr() };
        unsafe { D3DKMTEnumAdapters2(&mut list).ok().ok()? };
        let mut best: Option<Self> = None;
        for adapter in &adapters[..list.NumAdapters as usize] {
            let query = D3DKMT_QUERYSTATISTICS { AdapterLuid: adapter.AdapterLuid, ..Default::default() };
            let known = unsafe { D3DKMTQueryStatistics(&query) }.is_ok();
            let count = if known { unsafe { query.QueryResult.AdapterInformation.NodeCount } } else { 0 };
            let candidate = Self { adapter: *adapter, nodes: vec![0; count as usize], asked: None, turn: 0 };
            // A software adapter has one engine and no thermometer.
            if best.as_ref().is_none_or(|b| (candidate.heat().is_some(), count as usize) > (b.heat().is_some(), b.nodes.len())) {
                best = Some(candidate);
            }
        }
        best.filter(|gpu| !gpu.nodes.is_empty())
    }

    /// The busiest engine's share of the time since the last call, as Task Manager shows it.
    pub fn load(&mut self) -> f32 {
        let seconds = self.asked.replace(Instant::now()).map_or(0.0, |last| last.elapsed().as_secs_f32());
        let mut busiest = 0.0f32;
        self.turn = (self.turn + 1) % self.nodes.len();
        let turn = self.turn;
        for (i, before) in self.nodes.iter_mut().enumerate() {
            // Asking takes a while and most engines are never used, so those only get a look in turn.
            if *before == 0 && i != turn && seconds > 0.0 {
                continue;
            }
            let mut query = D3DKMT_QUERYSTATISTICS {
                Type: D3DKMT_QUERYSTATISTICS_NODE,
                AdapterLuid: self.adapter.AdapterLuid,
                ..Default::default()
            };
            query.Anonymous.QueryNode.NodeId = i as u32;
            if unsafe { D3DKMTQueryStatistics(&query) }.is_err() {
                continue;
            }
            let time = unsafe { query.QueryResult.NodeInformation.GlobalInformation.RunningTime };
            let worked = time - std::mem::replace(before, time);
            if seconds > 0.0 && worked != time {
                busiest = busiest.max(worked as f32 / 1e7 / seconds);
            }
        }
        busiest.min(1.0)
    }

    pub fn heat(&self) -> Option<f32> {
        let mut data = D3DKMT_ADAPTER_PERFDATA::default();
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.adapter.hAdapter,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: &mut data as *mut _ as *mut _,
            PrivateDriverDataSize: size_of_val(&data) as u32,
        };
        let known = unsafe { D3DKMTQueryAdapterInfo(&mut query) }.is_ok() && data.Temperature > 0;
        known.then(|| data.Temperature as f32 / 10.0)
    }
}
