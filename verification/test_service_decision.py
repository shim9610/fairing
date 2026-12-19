"""Compile isolated product mutations of the settings request path and require
service_proof.prove to reject each one."""
from types import SimpleNamespace

import service_proof
from test_credential_writes import run

CX = 'crates/fairing/src/screen/cx.rs'
GATED = 'return !self.requires_mediation() && self.allows(gate);'
ISSUE = """        if !request
            .settings_gate()
            .is_some_and(|gate| self.allows_settings_operation(gate, self.authority_stamp()))
        {"""
# label: (file, old text or None to append, new text)
CASES = {
    'level mode skips the operation gate': (CX, GATED, 'return !self.requires_mediation();'),
    'level mode checks only the network gate': (
        CX, GATED, 'return !self.requires_mediation()\n                && (gate != crate::settings::keys::NETWORK_EDIT || self.allows(gate));'),
    'token mode skips the retained authority': (
        CX, 'self.allows(gate) && self.can_queue_operation(stamp)\n    }\n\n    #[cfg(feature = "settings")]\n    pub(crate) fn request_settings_service',
        'self.allows(gate)\n    }\n\n    #[cfg(feature = "settings")]\n    pub(crate) fn request_settings_service'),
    'request sent without its decision': (CX, ISSUE, '        if request.settings_gate().is_none() {'),
    'request checked against another gate': (
        CX, '.is_some_and(|gate| self.allows_settings_operation(gate, self.authority_stamp()))',
        '.is_some_and(|_| self.allows_settings_operation(crate::settings::keys::WIFI_SCAN, self.authority_stamp()))'),
    'command built by a second caller': (CX, None, """
#[cfg(feature = "settings")]
impl Cx<'_> {
    pub(crate) fn scan_unchecked(&mut self) -> crate::services::ServiceResult {
        self.services.submit_settings(SettingsCommand(crate::services::ServiceRequest::WifiScan))
    }
}
"""),
}

UPDATE = 'crates/fairing/src/shell/update.rs'
HOST_CASES = {
    'quarantined shell commits a power request': (
        UPDATE, 'if self.faulted {\n            return Err(crate::services::ServiceError::new(', 'if self.faulted && false {\n            return Err(crate::services::ServiceError::new('),
    'power request committed before the quarantine check': (
        UPDATE, 'if self.faulted {\n            return Err(crate::services::ServiceError::new(',
        'let _ = self.services.submit_power(PowerCommand(request));\n        if self.faulted {\n            return Err(crate::services::ServiceError::new('),
    'product code calls the host power entry': (UPDATE, None, """
impl Shell {
    pub(crate) fn power_from_product(
        &mut self,
        request: crate::services::PowerRequest,
    ) -> crate::services::ServiceResult {
        self.commit_power(request)
    }
}
"""),
    'product code calls the host service entry': (UPDATE, None, """
impl Shell {
    pub(crate) fn service_from_product(&mut self) -> crate::services::ServiceResult {
        self.request_service(crate::services::ServiceRequest::WifiScan)
    }
}
"""),
}


def hosts(data):
    service_proof.prove('all', data)
    service_proof.host_sites({c['crate'] + '::' + b['id']: b for c in data for b in c['bodies']})


if __name__ == '__main__':
    run(SimpleNamespace(check=hosts), HOST_CASES, UPDATE, None, whole=True)

    run(SimpleNamespace(check=lambda data: service_proof.prove('all', data)), CASES, CX, None, whole=True)
