#!/usr/bin/env python3
"""Compile extension/bypass controls against the unchanged contract checker."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
from validation import require
import central_mediation as c
import mediation as m

ROOT=m.ROOT
OUT=ROOT/'target/assurance/protected-contracts/controls'
EXTENSION='''
pub(crate) trait ContractExtension { fn execute(&mut self, cx: &mut Cx<'_>); }
protected_contract!(operation Callback<dyn ContractExtension>, extension(), |body,cx|body.execute(cx));
'''
CASES=[
 ('detach-path-parent','crates/fairing/src/access/mediation.rs','AuthorityPath::new(gate, stamp, cx.authority_path())','AuthorityPath::new(gate, stamp, None)','detached-path-parent'),
 ('foreign-path-admission','crates/fairing/src/access/mediation.rs',None,"\npub(crate) fn foreign<R>(path:&AuthorityPath<'_>,cx:&mut Cx<'_>,op:impl FnOnce(&mut Cx<'_>)->R)->Option<R>{invoke(Admission::Path(path),cx,op)}\n",'unclassified-path-admission'),
 ('second-scope-entry','crates/fairing/src/access/mediation.rs',None,"\npub(crate) fn reenter(path:&AuthorityPath<'_>,cx:&mut Cx<'_>){let _=cx.with_protected_resources(path,fairing_widgets::kernel::Callback::new(|_:&mut Cx<'_>|()));}\n",'unclassified-scope-entry'),
 ('callable-thread-local','crates/fairing/src/access/session.rs','        let (index, allowed, revision) = RECENT.with_borrow(|recent| {',"        std::thread_local! { static HOOK: std::cell::RefCell<Option<Box<dyn Fn()>>> = const { std::cell::RefCell::new(None) }; }\n        HOOK.with_borrow(|hook| hook.as_ref().map(|_| ()));\n        let (index, allowed, revision) = RECENT.with_borrow(|recent| {",'executable-payload-export'),
 ('mint-on-denial','crates/fairing/src/access/protected_dispatch.rs','if allowed {','if !allowed {','authorized-once-wiring'),
 ('raw-once-execution','crates/fairing/src/access/protected.rs','super::invoke_gate(self.gate, cx, self.operation)','Some((self.operation)(cx))','authorized-once-wiring'),
 ('forge-once-admission','crates/fairing/src/access/mod.rs',None,"\nfn forge<T>(action:T,cx:&mut crate::Cx<'_>){let _=AdmittedOnce{action,cx};}\n",'compile:E0451'),
 ('extract-once-body','crates/fairing/src/access/mod.rs',None,"\nfn extract<F>(pending:AuthorizedFnOnce<'_,F>)->F{pending.operation}\n",'compile:E0616'),
 ('second-once-entry','crates/fairing/src/access/protected.rs',None,"\nimpl<F> AuthorizedFnOnce<'_,F>{fn unchecked(self)->F{self.operation}}\n",'authorized-once-wiring'),
 ('raw-layout-invocation','crates/fairing/src/layout/containers.rs','let out = actions.call2(cx.security(), &mut child, cx);','let out = Some(actions(&mut child,cx));','compile:E0618'),
 ('extract-layout-callback','crates/fairing/src/layout/rows.rs','let out = body.call3(cx.security(), ui, cx, rect);','let out=Some((body.0)(ui,cx,rect));','compile:E0616'),
 ('unbound-layout-argument','crates/fairing/src/layout/containers.rs',None,"\nfn raw(ui:&mut Ui,cx:&mut Cx<'_>){let _=header(ui,cx,\"title\",None,|_:&mut Ui,_:&mut Cx<'_>|());}\n",'compile:E0308'),
 ('unclassified-protocol','crates/fairing/src/access/mediation/execution.rs',None,"\npub(crate)trait HiddenProtocol{fn execute(&mut self,cx:&mut Cx<'_>);}\npub(crate)fn bypass_unknown<T:HiddenProtocol>(body:&mut T,cx:&mut Cx<'_>){body.execute(cx)}\n",'unguarded-payload-entry'),
 ('unclassified-payload-shape','crates/fairing/src/access/mediation/execution.rs',None,"\ntrait Opaque{type Item;}\nprotected_contract!(carrier struct Hidden<T:Opaque>:T::Item {body:T::Item});\n",'unclassified-payload-contract'),
 ('false-dynamic-payload','crates/fairing/src/access/mediation/execution.rs',None,"\npub(crate)trait HiddenProtocol{fn execute(&mut self,cx:&mut Cx<'_>);}\nprotected_contract!(carrier struct Hidden: () {body:Box<dyn HiddenProtocol>});\nimpl Hidden{pub(crate)fn bypass(&mut self,cx:&mut Cx<'_>){self.body.execute(cx);}}\n",'carrier-payload-contract-mismatch'),
 ('false-callable-payload','crates/fairing/src/access/mediation/execution.rs',None,"\nprotected_contract!(carrier struct Hidden: () {body:Box<dyn FnMut()>});\nimpl Hidden{pub(crate)fn bypass(&mut self){(self.body)();}}\n",'carrier-payload-contract-mismatch'),
 ('false-generic-payload','crates/fairing/src/access/mediation/execution.rs',None,"\nprotected_contract!(carrier struct Hidden<T: ?Sized>: () {body:Box<T>});\nimpl<T:?Sized>Hidden<T>{pub(crate)fn export(self)->Box<T>{self.body}}\n",'carrier-payload-contract-mismatch'),
 ('one-line-extension','crates/fairing/src/access/mediation/execution.rs',None,EXTENSION,None),
 ('extension-bypass','crates/fairing/src/access/mediation/execution.rs',None,EXTENSION+'''\nimpl Callback<dyn ContractExtension> { pub(crate) fn bypass(&mut self,cx:&mut Cx<'_>) {self.body.execute(cx);} }\n''','unguarded-payload-entry'),
 ('generic-one-line-extension','crates/fairing/src/access/mediation/execution.rs',None,EXTENSION.split('protected_contract!')[0]+"protected_contract!(operation [T: ContractExtension] Callback<T>, extension_generic(), |body,cx|body.execute(cx));\n",None),
 ('generic-extension-bypass','crates/fairing/src/access/mediation/execution.rs',None,EXTENSION.split('protected_contract!')[0]+"protected_contract!(operation [T: ContractExtension] Callback<T>, extension_generic(), |body,cx|body.execute(cx));\nimpl<T:ContractExtension> Callback<T>{pub(crate)fn bypass_generic(&mut self,cx:&mut Cx<'_>){self.body.execute(cx);}}\n",'unguarded-payload-entry'),
 ('forged-admission-cut','crates/fairing/src/access/mediation/execution.rs',None,EXTENSION+"impl Callback<dyn ContractExtension>{pub(crate)fn forged_cut(&mut self,cx:&mut Cx<'_>){super::protected_dispatch::invoke(true,||self.body.execute(cx));}}\n",'unproved-admission-cut'),
 ('duplicate-entry','crates/fairing/src/access/mediation/execution.rs',None,EXTENSION+"protected_contract!(operation Callback<dyn ContractExtension>, double_entry(), |body,cx|{body.execute(cx);body.execute(cx)});\n",'multiple-protected-entries'),
 ('looped-entry','crates/fairing/src/access/mediation/execution.rs',None,EXTENSION+"protected_contract!(operation Callback<dyn ContractExtension>, looped_entry(), |body,cx|{for _ in 0..2 {body.execute(cx);}});\n",'kernel-adapter-cycle'),
 ('iterator-entry','crates/fairing/src/access/mediation/execution.rs',None,EXTENSION+"protected_contract!(operation Callback<dyn ContractExtension>, iterated_entry(), |body,cx|{(0..2).for_each(|_|body.execute(cx));});\n",'unknown-bridge-forwarding'),
 ('lazy-iterator-entry','crates/fairing/src/access/mediation/execution.rs',None,EXTENSION+"protected_contract!(operation Callback<dyn ContractExtension>, mapped_entry(), |body,cx|{let _:Vec<_>=(0..2).map(|_|body.execute(cx)).collect();});\n",'unknown-bridge-forwarding'),
 ('nested-once-duplicate','crates/fairing/src/access/mediation/execution.rs',None,EXTENSION+"protected_contract!(operation Callback<dyn ContractExtension>, nested_duplicate(), |body,cx|{Some(()).map(|_|body.execute(cx));Some(()).map(|_|body.execute(cx));});\n",'multiple-protected-entries'),
 ('once-forwarded-extension','crates/fairing/src/access/mediation/execution.rs',None,EXTENSION+"protected_contract!(operation Callback<dyn ContractExtension>, once_entry(), |body,cx|{Some(()).map(|_|body.execute(cx));});\n",None),
 ('raw-protocol-call','crates/fairing/src/screen/mod.rs',None,"\npub(crate) fn bypass(screen:&mut dyn Screen,ui:&mut egui::Ui,cx:&mut Cx<'_>){screen.ui(ui,cx);}\n",'raw-protocol-reference-outside-kernel'),
 ('raw-protocol-storage','crates/fairing/src/screen/mod.rs',None,'\nstruct Bypass { body:Box<dyn Screen> }\n','raw-protocol-storage'),
 ('raw-extraction','crates/fairing/src/access/mediation/execution.rs',None,'\nimpl ScreenStorage {pub(crate) fn bypass(self)->Option<Box<dyn Screen>>{self.body}}\n','raw-payload-return'),
 ('generic-helper-export','crates/fairing/src/access/mediation/execution.rs',None,'\nimpl<T:?Sized> Callback<T>{pub(crate) fn bypass(self,slot:&mut Option<Box<T>>){sink(self.body,slot);}}\nfn sink<T:?Sized>(body:Box<T>,slot:&mut Option<Box<T>>){*slot=Some(body);}\n','executable-payload-write-through-borrow'),
 ('unregistered-storage','crates/fairing/src/access/mediation/execution.rs',None,'\nstruct Bypass<T>{payload:T}\n','unclassified-executable-storage'),
 ('forged-contract','crates/fairing/src/access/mediation/execution.rs',None,'\nstruct Bypass;impl super::contract::Carrier for Bypass{type Payload=dyn Screen;}\n','contract-not-generated'),
 ('exposed-payload','crates/fairing/src/access/mediation/execution.rs','    body: Option<Box<dyn Screen>>,','    pub(crate) body: Option<Box<dyn Screen>>,','payload-field-visibility'),
 ('macro-bypass','crates/fairing/src/access/mediation/execution.rs','self.invoke(requirement,cx,fairing_widgets::kernel::Callback::new(|body:&mut dyn Screen,cx:&mut Cx<\'_>|body.$name($($arg,)*cx)));','if let Some(body)=&mut self.body {body.$name($($arg,)*cx);}','unguarded-payload-entry'),
 ('discard-widget-policy','crates/fairing/src/screen/cx.rs','security: policy.context(),','security: fairing_widgets::kernel::SecurityContext::public(),','compile:E0308'),
 ('discard-ancestors','crates/fairing/src/screen/cx.rs','binding: Some(ProtectedBinding {\n                security: policy.context(),\n                path,\n            }),','binding: None,','scope-context-contract'),
 ('swap-widget-policy','crates/fairing/src/screen/cx.rs','let mut scoped = Cx {\n            binding: Some(ProtectedBinding {\n                security: policy.context(),','let other = fairing_widgets::kernel::Policy::new(&check); let mut scoped = Cx {\n            binding: Some(ProtectedBinding {\n                security: other.context(),','scope-callback-forwarding'),
 ('public-widget-binding','crates/fairing/src/screen/cx.rs','WidgetCx::protected(binding.security, resources)','WidgetCx::protected(crate::SHELL_UI, resources)','compile:E0308'),
 ('overwrite-widget-binding','crates/fairing/src/screen/cx.rs',None,"\nfn swap_binding(cx: &mut fairing_widgets::WidgetCx<'_>) { cx.security = crate::SHELL_UI; }\n",'compile:E0616'),
 ('invalid-ancestor-type','crates/fairing/src/screen/cx.rs','security: policy.context(),\n                path,','security: policy.context(),\n                path: None,','compile:E0308'),
 ('replace-global-icons','crates/fairing/src/screen/cx.rs','icons: &mut icons,','icons: &mut *self.icons,','scoped-resource-aliases-global'),
 ('wrong-permission','crates/fairing/src/screen/cx.rs','self.access.allows(gate)','self.access.allows(&Gate::borrowed("public"))','context-observer-binding'),
 ('external-forwarding','crates/fairing/src/access/mediation/execution.rs',None,"\nimpl ActionCallback{pub(crate)fn bypass(&mut self,cx:&mut Cx<'_>){let _=Some(cx).map(&mut *self.body);}}\n",'unguarded-payload-entry'),
 ('helper-repeat','crates/fairing/src/access/mediation/execution.rs',None,EXTENSION+"protected_contract!(operation Callback<dyn ContractExtension>, helper_repeat(), |body,cx|{crate::screen::review_repeat(||body.execute(cx));});\n",'callback-without-fresh-admission', [('crates/fairing/src/screen/mod.rs',None,'\npub(crate)fn review_repeat(mut f:impl FnMut()){f();f();}\n')]),
 ('nested-return','crates/fairing/src/access/mediation/execution.rs',None,EXTENSION+"protected_contract!(operation Callback<dyn ContractExtension>, nested_return(), |body,cx|{let _=super::invoke_gate(&Gate::borrowed(\"view\"),cx,|cx|body.execute(cx));body.execute(cx);});\n",'callback-without-fresh-admission'),
 ('private-payload-loan','crates/fairing/src/access/mediation.rs',None,"\nfn borrow_payload<T:?Sized>(callback:&mut execution::Callback<T>,cx:&mut Cx<'_>){let _=callback.invoke(cx,|_,_|());}\n",'compile:E0624'),
 ('consumed-execution-token','crates/fairing/src/access/mediation.rs',None,"\nfn replay(token:super::protected_dispatch::ExecutionToken<impl FnOnce()>){token.execute();token.execute();}\n",'compile:E0382'),
 ('forged-execution-token','crates/fairing/src/access/mediation.rs',None,"\nfn forge(){let _=super::protected_dispatch::ExecutionToken{callback:||()};}\n",'compile:E0451'),
 ('borrowed-execution-token','crates/fairing/src/access/mediation.rs',None,"\nfn borrow_token(token:&super::protected_dispatch::ExecutionToken<impl FnOnce()>){token.execute();}\n",'compile:E0507'),
 ('forged-queue-admission','crates/fairing/src/shell/navigation.rs',None,"\nfn forge()->crate::access::operation_admission::Admitted<u8>{crate::access::operation_admission::Admitted{payload:0,admission:None}}\n",'compile:E0451'),
 ('queued-payload-read','crates/fairing/src/shell/navigation.rs',None,"\nfn peek(queued:&crate::access::operation_admission::Queued<crate::services::PowerRequest>)->&crate::services::PowerRequest{&queued.payload}\n",'compile:E0616'),
 ('queued-request-replay','crates/fairing/src/shell/navigation.rs',None,"\nfn replay(queued:crate::access::operation_admission::Queued<crate::services::PowerRequest>,access:&crate::access::Access){let _=queued.redeem(access);let _=queued.redeem(access);}\n",'compile:E0382'),
 ('forged-credential-guard','crates/fairing/src/access/mod.rs',None,"\n#[cfg(feature=\"settings\")]\nfn forge_guard(guard:credential_kernel::CredentialGuard<'_>)->bool{guard.allows(\"settings.credentials.remove\")}\n",'compile:E0603'),
 ('credential-admin-field-read','crates/fairing/src/access/mod.rs',None,"\n#[cfg(feature=\"settings\")]\nfn take_admin(session:&mut credential_kernel::AdminSession<'_>)->AdminResult{session.admin.remove(\"id\")}\n",'compile:E0616'),
 ('credential-batch-read','crates/fairing/src/access/mod.rs',None,"\n#[cfg(feature=\"settings\")]\nfn read_batch(batch:credential_kernel::CredentialBatch)->Vec<CredentialOp>{batch.0}\n",'compile:E0616'),
 ('forged-setting-write','crates/fairing/src/shell/settings_dispatch.rs',None,"\nfn forge()->WriteCommand{WriteCommand(crate::services::ServiceRequest::WifiEnabled(true))}\n",'compile:E0423'),
 ('setting-origin-field-read','crates/fairing/src/shell/settings_dispatch.rs',None,"\nfn peek(origin:&WriteOrigin)->bool{matches!(origin.0,_)}\n",'compile:E0616'),
 ('setting-write-replay','crates/fairing/src/shell/settings_dispatch.rs',None,"\nfn replay(command:WriteCommand){let _=command.take();let _=command.take();}\n",'compile:E0382'),
 ('layout-cannot-execute','crates/fairing/src/elements.rs',None,"\nfn escalate_layout<P:Permission>(token:LayoutToken<P>){token.execute();}\n",'compile:E0599'),

 ('layout-validate-bypass','crates/fairing/src/elements/dispatch.rs',
  "pub(super) fn validate(&self, cx: &Cx<'_>, stamp: Stamp) -> bool {\n        if !self.layout.valid(cx)",
  "pub(super) fn validate(&self, cx: &Cx<'_>, stamp: Stamp) -> bool {\n        if false && !self.layout.valid(cx)",'layout-entry-guard'),
 ('layout-paint-bypass','crates/fairing/src/elements/dispatch.rs',
  "if !self.layout.valid(cx) {\n            return false;\n        }\n        match &mut self.node",
  "if false && !self.layout.valid(cx) {\n            return false;\n        }\n        match &mut self.node",'layout-entry-guard'),
 ('layout-verdict-inverted','crates/fairing/src/elements/dispatch.rs',
  "pub(super) fn validate(&self, cx: &Cx<'_>, stamp: Stamp) -> bool {\n        if !self.layout.valid(cx)",
  "pub(super) fn validate(&self, cx: &Cx<'_>, stamp: Stamp) -> bool {\n        if self.layout.valid(cx)",'layout-refusal-not-closed'),

 ('layout-root-bypass','crates/fairing/src/elements.rs','if !plan.validate(cx, stamp) {','if false && !plan.validate(cx, stamp) {','layout-root-guard'),

 ('layout-entry-field-write','crates/fairing/src/elements/dispatch.rs',
  "        // The complete plan was validated once before painting.",
  "        let alias = &mut *cx;\n        alias.pane.is_focused = false;\n        // The complete plan was validated once before painting.", 'layout-entry-mutation'),

]

def main():
 parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--only',action='append',choices=[x[0] for x in CASES]);args=parser.parse_args()
 cases=[case for case in CASES if not args.only or case[0] in args.only]
 OUT.mkdir(parents=True,exist_ok=True);report=OUT/'summary.json';report.unlink(missing_ok=True)
 before=m.source_hashes();selected=subprocess.check_output(['git','ls-files','-z','--cached','--others','--exclude-standard'],cwd=ROOT).decode().split('\0');results=[]
 with tempfile.TemporaryDirectory(prefix='contract-controls-',dir=ROOT/'target') as temporary:
  checkout=Path(temporary)
  for name in selected:
   if not name or not(name.startswith(('crates/','verification/','xtask/','.cargo/')) or name in ('Cargo.toml','Cargo.lock','rust-toolchain.toml')):continue
   path=ROOT/name
   if path.is_file():dest=checkout/name;dest.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(path,dest)
  m.ROOT=checkout;m.OUT=checkout/'target/mediation';m.OUT.mkdir(parents=True)
  (m.OUT/'build').symlink_to(ROOT/'target/mediation/build',target_is_directory=True)
  for label,file,old,new,expected,*extra in cases:
   edits=[(file,old,new)]+(extra[0] if extra else [])
   originals={}
   for edit_file,edit_old,edit_new in edits:
    path=checkout/edit_file;original=path.read_text();originals[path]=original
    if edit_old is not None:require(original.count(edit_old)==1, (label,edit_old))
    path.write_text(original+edit_new if edit_old is None else original.replace(edit_old,edit_new,1))
   try:
    m.build('all')
    require(not (expected or '').startswith('compile:'), 'Invalid type boundary compiled: '+label)
    m.graph('all');data=[json.loads((m.OUT/'all'/(n+'.json')).read_text())for n in m.CRATES]
    outcome=c.analyze(data);kinds={e['kind']for e in outcome['errors']}
    if outcome['unguarded_payload_entries']:kinds.add('unguarded-payload-entry')
    if expected:
     require(outcome['status']=='rejected' and expected in kinds, (label,outcome))
    else:
     require(outcome['status']=='registered-payload-confinement-checked', (label,outcome))
     require(any(p.endswith('::ContractExtension')for p in c.PROTOCOLS), 'New protocol was not discovered automatically')
    (OUT/(label+'.json')).write_text(json.dumps(outcome,indent=2)+'\n')
    results.append({'case':label,'status':'compiled-and-rejected' if expected else 'compiled-and-automatically-covered','reason':expected})
    print(label+': '+results[-1]['status'],flush=True)
   except subprocess.CalledProcessError:
    log=(m.OUT/'all/compiler.log').read_text()
    shutil.copy2(m.OUT/'all/compiler.log',OUT/(label+'-compiler.log'))
    if not (expected or '').startswith('compile:'):raise
    require('error['+expected.split(':',1)[1]+']' in log,(label,log[-6000:]))
    results.append({'case':label,'status':'type-boundary-rejected','reason':expected})
    print(label+': type-boundary-rejected',flush=True)
   finally:
    for path,original in originals.items():path.write_text(original)
 m.ROOT=ROOT;m.OUT=ROOT/'target/mediation'
 require(m.source_hashes()==before, 'Source changed while checking contract controls')
 report.write_text(json.dumps({'inputs':before,'controls':results},indent=2)+'\n')
if __name__=='__main__':main()
