use miniquad::native::android::ndk_sys;

#[no_mangle]
pub extern "C" fn Java_darkfi_darkfi_1app_MainActivity_radioCommand(
    _env: *mut ndk_sys::JNIEnv,
    _class: ndk_sys::jclass,
    session: i32,
    command: i32,
) -> u8 {
    let Some(god) = crate::GOD.get() else { return 0 };

    u8::from(god.app.radio.android_command(session, command))
}

#[no_mangle]
pub extern "C" fn Java_darkfi_darkfi_1app_MainActivity_radioMetadata(
    env: *mut ndk_sys::JNIEnv,
    _class: ndk_sys::jclass,
    session: i32,
) -> ndk_sys::jstring {
    let Some(god) = crate::GOD.get() else { return std::ptr::null_mut() };

    let metadata = god.app.radio.android_metadata(session);

    let utf16: Vec<u16> = metadata.encode_utf16().collect();

    unsafe {
        let Some(new_string) = (**env).NewString else { return std::ptr::null_mut() };

        new_string(env, utf16.as_ptr(), utf16.len() as i32)
    }
}
