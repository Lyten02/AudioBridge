# JNI entry points are resolved by name from libaudiobridge.so.
-keep class app.audiobridge.NativeBridge { *; }
# Native code calls the methods of the registered listeners by name.
-keep interface app.audiobridge.StatusListener { *; }
-keep class * implements app.audiobridge.StatusListener {
    public void onStatus(java.lang.String);
    public void onRemoteMic(boolean);
    public void onRemoteVolume(int);
    public void onRemoteMuted(java.lang.String, boolean);
    public void onRemoteHeadset(java.lang.String);
}
-keep interface app.audiobridge.UiListener { *; }
-keep class * implements app.audiobridge.UiListener {
    public void onUiEvent(java.lang.String);
}
