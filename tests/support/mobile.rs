use nsh_core::Edges;
use nsh_core::platform::{Idiom, Os};
use nsh_engine::{EngineConfig, Points, Size};
use nsh_testing::Headless;

pub fn mobile_config() -> EngineConfig {
    let mut config = EngineConfig::new(abyssseek::app_root());
    config.viewport = Size::new(Points(411.0), Points(915.0));
    config.environment.os = Os::Android;
    config.environment.idiom = Idiom::Phone;
    config.environment.safe_area = Edges {
        top: Points(24.0),
        right: Points(0.0),
        bottom: Points(16.0),
        left: Points(0.0),
    };
    config
}

pub fn start_mobile() -> Headless {
    Headless::start(mobile_config()).unwrap()
}
