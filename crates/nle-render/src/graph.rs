//! Logical render-graph planner. Composite effects for one layer collapse into a single pass.
//! The executor ping-pongs two transient targets so a layer can read the previous result.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphStage {
    Upload,
    ColorConvert,
    LayerComposite,
    FxChain,
    Output,
    Readback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphPass {
    pub stage: GraphStage,
    pub draws: u32,
    /// Ping-pong slot count touched by this pass. Composite and FX share two transients.
    pub transient_slots: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameGraphDesc {
    pub layers: u32,
    pub color_convert: bool,
    pub fx: bool,
    pub readback: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameGraph {
    pub passes: Vec<GraphPass>,
    pub transient_targets: u32,
}

impl FrameGraph {
    pub fn composite_draws(&self) -> u32 {
        self.passes
            .iter()
            .filter(|p| p.stage == GraphStage::LayerComposite)
            .map(|p| p.draws)
            .sum()
    }

    pub fn stage_count(&self, stage: GraphStage) -> usize {
        self.passes.iter().filter(|p| p.stage == stage).count()
    }
}

/// Builds the pass list. All layers become one [`GraphStage::LayerComposite`] record.
pub fn plan_frame_graph(desc: FrameGraphDesc) -> FrameGraph {
    let mut passes = Vec::with_capacity(6);
    passes.push(GraphPass {
        stage: GraphStage::Upload,
        draws: 1,
        transient_slots: 0,
    });
    if desc.color_convert {
        passes.push(GraphPass {
            stage: GraphStage::ColorConvert,
            draws: 1,
            transient_slots: 1,
        });
    }
    let layers = desc.layers.max(1);
    passes.push(GraphPass {
        stage: GraphStage::LayerComposite,
        draws: layers,
        transient_slots: 2,
    });
    if desc.fx {
        passes.push(GraphPass {
            stage: GraphStage::FxChain,
            draws: 3,
            transient_slots: 2,
        });
    }
    passes.push(GraphPass {
        stage: GraphStage::Output,
        draws: 1,
        transient_slots: 0,
    });
    if desc.readback {
        passes.push(GraphPass {
            stage: GraphStage::Readback,
            draws: 1,
            transient_slots: 0,
        });
    }
    FrameGraph {
        passes,
        transient_targets: 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_four_layers_into_one_composite_pass() {
        let graph = plan_frame_graph(FrameGraphDesc {
            layers: 4,
            color_convert: true,
            fx: true,
            readback: true,
        });
        assert_eq!(graph.stage_count(GraphStage::LayerComposite), 1);
        assert_eq!(graph.composite_draws(), 4);
        assert_eq!(graph.stage_count(GraphStage::ColorConvert), 1);
        assert_eq!(graph.stage_count(GraphStage::FxChain), 1);
        assert!(graph.transient_targets <= 4);
        let order: Vec<_> = graph.passes.iter().map(|p| p.stage).collect();
        assert_eq!(
            order,
            vec![
                GraphStage::Upload,
                GraphStage::ColorConvert,
                GraphStage::LayerComposite,
                GraphStage::FxChain,
                GraphStage::Output,
                GraphStage::Readback,
            ]
        );
    }
}
