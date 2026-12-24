"""Compile isolated product mutations of the stored-screen call path and require
the admission analysis to stop crediting the screen calls."""
from types import SimpleNamespace

import central_mediation
from mediation import require
from test_credential_writes import run

FILE = 'crates/fairing/src/access/mediation/execution.rs'
STORED = 'fairing::access::mediation::execution::ScreenStorage::'
TYPE = "fairing_widgets::kernel::Callback<impl FnOnce(&mut dyn Screen, &mut Cx<'_>) -> R>"
RUN = '(cx.security(), body, cx)'
WRAPPED = 'self.invoke(requirement,cx,fairing_widgets::kernel::Callback::new('
BACK = """        self.invoke(
            requirement,
            cx,
            fairing_widgets::kernel::Callback::new(|body: &mut dyn Screen, cx: &mut Cx<'_>| {
                body.on_back(cx)
            }),
        )"""
# label: (file, old text, new text)
CASES = {
    'receiver hands the callback to an unadmitted runner': (
        FILE, '        let Self { body, factory } = self;\n', f"""        let Self {{ body, factory }} = self;
        fn unchecked<R>(operation: {TYPE}, body: &mut dyn Screen, cx: &mut Cx<'_>) -> Option<R> {{
            operation.call2{RUN}
        }}
        if let Some(body) = body.as_mut() {{
            return unchecked(operation, &mut **body, cx);
        }}
"""),
    'closure also called where it is written': (FILE, BACK, """        let run = |body: &mut dyn Screen, cx: &mut Cx<'_>| body.on_back(cx);
        if let Some(body) = self.body.as_mut() {
            run(&mut **body, cx);
        }
        self.invoke(requirement, cx, fairing_widgets::kernel::Callback::new(run))"""),
    'callback run by a function without admission': (
        FILE, WRAPPED, f"""let _ = requirement;
            fn raw<R>(body: &mut dyn Screen, cx: &mut Cx<'_>, operation: {TYPE}) -> Option<R> {{
                operation.call2{RUN}
            }}
            raw(&mut **self.body.as_mut().unwrap(),cx,fairing_widgets::kernel::Callback::new("""),
}


def check(data):
    """Each stored-screen call is reachable only past an admission."""
    data[0]['_profile'] = 'all'
    result = central_mediation.analyze(data)
    calls = {(STORED + name + '::{closure#0}', 0) for name in ('ui', 'on_lifecycle', 'on_result', 'on_back')}
    short = lambda sites: str(sorted(site[0][len(STORED):] for site in sites))
    single = {target for _, target in central_mediation.payload_edges(data)}
    require(calls <= single, 'callback has no single checked call: ' + short(calls - single))
    missing = sorted(calls - {tuple(site) for site in result['guarded_sites']})
    require(not missing, 'screen call not behind admission: ' + short(missing) + ' ' + str(sorted({e['kind'] for e in result['errors']})))
    require(not result['errors'], 'bypass: ' + str(result['errors'][:1]))
    return calls


if __name__ == '__main__':
    run(SimpleNamespace(check=check), CASES, FILE, 4, whole=True)
