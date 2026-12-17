//! javax.net.ssl.SSLContext host shims.

use crate::vm::native::*;

/// Native methods for Ljavax/net/ssl/SSLContext;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljavax/net/ssl/SSLContext;"]
        static "getInstance" "(Ljava/lang/String;)Ljavax/net/ssl/SSLContext;" => |vm, _| opaque_object(vm, "Ljavax/net/ssl/SSLContext;");
        instance "getSocketFactory" "()Ljavax/net/ssl/SSLSocketFactory;" =>
            |vm, _args| opaque_object(vm, "Ljavax/net/ssl/SSLSocketFactory;");
        instance "init" "([Ljavax/net/ssl/KeyManager;[Ljavax/net/ssl/TrustManager;Ljava/security/SecureRandom;)V" => return_void;
};
