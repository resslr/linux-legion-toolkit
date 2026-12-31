use serde::Serialize;

use crate::{
    Error, Result, Sysfs,
    battery::{self, Battery},
    features::{self, Feature, FeatureId},
    lighting,
    machine::Machine,
    sensors::{self, Fan, Temperature},
    tuning::{self, Limit},
};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    pub machine: Machine,
    pub features: Vec<Feature>,
    pub limits: Vec<Limit>,
    pub fans: Vec<Fan>,
    pub temperatures: Vec<Temperature>,
    pub battery: Option<Battery>,
    pub problems: Vec<String>,
    pub lighting: bool,
}

impl Status {
    pub fn read(sys: &Sysfs) -> Result<Self> {
        let mut found = Vec::new();
        let mut problems = Vec::new();
        for id in FeatureId::ALL {
            match features::read(sys, id) {
                Ok(feature) => found.push(feature),
                Err(Error::Unsupported(_)) => {}
                Err(e) => problems.push(format!("{id}: {e}")),
            }
        }
        Ok(Self {
            machine: Machine::read(sys)?,
            features: found,
            limits: tuning::limits(sys),
            fans: sensors::fans(sys),
            temperatures: sensors::temperatures(sys),
            battery: battery::read(sys),
            problems,
            lighting: lighting::kind(sys).is_some(),
        })
    }
}
