pub mod ci_01_cache;
pub mod ci_01_contract;
pub mod ci_01_orchestrator;
pub mod ci_01_schedule;
pub mod ci_01_transport;
pub mod ci_01_worker;

#[allow(clippy::result_large_err)]
pub mod wire {
    tonic::include_proto!("yeti.ci.v1");
}
