/// The luminances of an output's image description, in cd/m² (nits). An event the compositor did not send is None.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Luminance {
    /// `luminances`: the primary colour volume's range and its reference white.
    pub min: Option<f32>,
    pub max: Option<f32>,
    pub reference: Option<f32>,
    /// `target_luminance`: the range the description targets, the display's own (ST 2086's mastering display).
    pub target_min: Option<f32>,
    pub target_max: Option<f32>,
    /// `target_max_cll` and `target_max_fall` (CTA-861-H); 0 is "unknown", given as None.
    pub max_cll: Option<f32>,
    pub max_fall: Option<f32>,
    /// `tf_named`: wp_color_manager_v1.transfer_function.
    pub transfer: Option<u32>,
}
