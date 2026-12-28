pub mod audio;

/// Asks for microphone access where the OS requires it (Android's
/// `RECORD_AUDIO` runtime permission); elsewhere recording needs no prompt.
pub async fn ensure_microphone_permission() -> Result<(), ()> {
    #[cfg(target_os = "android")]
    {
        let answers = nsh::permissions::request(&["android.permission.RECORD_AUDIO"])
            .await
            .map_err(|_| ())?;
        match answers.as_slice() {
            [nsh::permissions::Permission::Granted] => Ok(()),
            _ => Err(()),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(())
    }
}
