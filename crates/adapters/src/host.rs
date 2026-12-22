//! This computer, as the engine sees it: ticket workspaces now; services and module events
//! when they are built (milestones M8 and M9).

use crate::workspace::Workspaces;
use domain::types::{CommitSha, ProjectId, ServiceId, TicketId};
use engine::{AdapterError, Host};

pub(crate) const SERVICES_NOT_BUILT: &str = "Keeping services running is not built yet.";
pub(crate) const MODULES_NOT_BUILT: &str = "Add-ons are not built yet.";

#[derive(Debug)]
pub struct LocalHost {
    workspaces: Workspaces,
}

impl LocalHost {
    pub fn new(workspaces: Workspaces) -> LocalHost {
        LocalHost { workspaces }
    }
}

impl Host for LocalHost {
    fn remove_workspace(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        salvage: bool,
    ) -> Result<(), AdapterError> {
        self.workspaces.remove(project, ticket, salvage).map(|_| ())
    }

    fn start_service(
        &self,
        _service: &ServiceId,
        _project: Option<&ProjectId>,
        _commit: Option<&CommitSha>,
    ) -> Result<(), AdapterError> {
        Err(AdapterError::Refused(SERVICES_NOT_BUILT.to_string()))
    }

    fn stop_service(
        &self,
        _service: &ServiceId,
        _commit: Option<&CommitSha>,
    ) -> Result<(), AdapterError> {
        Err(AdapterError::Refused(SERVICES_NOT_BUILT.to_string()))
    }

    fn module_event(
        &self,
        _module: &str,
        _name: &str,
        _payload: &serde_json::Value,
    ) -> Result<(), AdapterError> {
        Err(AdapterError::Refused(MODULES_NOT_BUILT.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Temp, imported, project};

    #[test]
    fn what_is_not_built_says_so_and_removing_nothing_is_fine() {
        let temp = Temp::new();
        let host = LocalHost::new(Workspaces::new(imported(&temp)));
        let service = ServiceId::parse("web").unwrap();
        let ticket = TicketId::parse("APP-1").unwrap();
        host.remove_workspace(&project(), &ticket, true).unwrap();
        for got in [
            host.start_service(&service, None, None),
            host.stop_service(&service, None),
            host.module_event("m", "e", &serde_json::Value::Null),
        ] {
            let Err(AdapterError::Refused(why)) = got else {
                panic!("{got:?}");
            };
            assert!(why.ends_with("not built yet."), "{why}");
        }
    }
}
