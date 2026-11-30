#![no_main]
libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    fairing_assurance::sessions::routed_auth_history(data);
});
