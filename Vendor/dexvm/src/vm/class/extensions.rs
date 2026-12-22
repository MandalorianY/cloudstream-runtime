//! Compatibility classes used by extension bytecode.

use super::*;

pub(super) const COMPAT: &[ShimDef] = shim_classes! {
    all() => {
        shim!(class "Ljava/util/concurrent/ArrayBlockingQueue;" extends "Ljava/util/AbstractCollection;" implements ["Ljava/util/concurrent/BlockingQueue;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/text/ParseException;" extends "Ljava/lang/Exception;"),
        shim!(class "Ljava/io/File;" statics {
            "separator": "Ljava/lang/String;" => Lazy(native::lazy_file_separator);
        }),
        shim!(class "Ljava/io/DataInputStream;" extends "Ljava/io/FilterInputStream;"),
        shim!(class "Ljava/io/DataOutputStream;" extends "Ljava/io/FilterOutputStream;"),
        shim!(class "Ljava/io/EOFException;" extends "Ljava/io/IOException;"),
        shim!(class "Ljava/io/FileNotFoundException;" extends "Ljava/io/IOException;"),
        shim!(class "Ljava/io/FileInputStream;" extends "Ljava/io/InputStream;"),
        shim!(class "Ljava/io/FileDescriptor;"),
        shim!(class "Ljava/util/zip/ZipFile;" implements ["Ljava/io/Closeable;"]),
        shim!(class "Ljava/io/FileOutputStream;" extends "Ljava/io/OutputStream;"),
        shim!(class "Ljava/nio/Buffer;"),
        shim!(class "Ljava/nio/ByteBuffer;" extends "Ljava/nio/Buffer;"),
        shim!(class "Ljava/nio/CharBuffer;" extends "Ljava/nio/Buffer;"),
        shim!(class "Ljava/nio/BufferOverflowException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/nio/BufferUnderflowException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/nio/ByteOrder;" statics {
            "BIG_ENDIAN" => Lazy(native::lazy_big_endian);
            "LITTLE_ENDIAN" => Lazy(native::lazy_little_endian);
        }),
        shim!(class "Ljava/nio/charset/CharsetDecoder;"),
        shim!(class "Ljava/nio/charset/MalformedInputException;" extends "Ljava/nio/charset/CharacterCodingException;"),
        shim!(class "Ljava/nio/charset/CodingErrorAction;" statics {
            "REPORT" => Lazy(native::lazy_report);
            "REPLACE" => Lazy(native::lazy_replace);
            "IGNORE" => Lazy(native::lazy_ignore);
        }),
        shim!(class "Ljava/nio/charset/CharsetEncoder;"),
        shim!(class "Ljava/util/Base64$Decoder;"),
        shim!(class "Ljava/util/Base64$Encoder;"),
        shim!(class "Ljava/util/Base64;"),
        shim!(class "Lkotlin/io/encoding/Base64;" statics {
            "Default": "Lkotlin/io/encoding/Base64$Default;" => Lazy(native::lazy_base64_default);
        }),
        shim!(class "Lkotlin/io/encoding/Base64$Default;" extends "Lkotlin/io/encoding/Base64;" flags (ACC_FINAL)),
        shim!(class "Ljava/util/GregorianCalendar;" extends "Ljava/util/Calendar;"),
        shim!(class "Ljava/util/TreeMap;" extends "Ljava/util/AbstractMap;" implements ["Ljava/util/NavigableMap;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"] fields { comparator: "Ljava/util/Comparator;"; }),
        shim!(class "Ljava/util/UUID;"),
        shim!(class "Ljava/util/Currency;" implements ["Ljava/io/Serializable;"]),
        shim!(class "Ljava/math/BigDecimal;"),
        shim!(class "Ljava/math/BigInteger;" statics {
            "ZERO" => Lazy(native::lazy_biginteger::<0>);
            "ONE" => Lazy(native::lazy_biginteger::<1>);
            "TWO" => Lazy(native::lazy_biginteger::<2>);
            "TEN" => Lazy(native::lazy_biginteger::<10>);
        }),
        shim!(class "Ljava/lang/ref/ReferenceQueue;"),
        shim!(class "Ljava/lang/ref/SoftReference;" extends "Ljava/lang/ref/Reference;"),
        shim!(class "Ljava/security/DigestException;" extends "Ljava/lang/Exception;"),
        shim!(class "Ljava/security/InvalidParameterException;" extends "Ljava/lang/IllegalArgumentException;"),
        shim!(class "Ljava/security/KeyFactory;"),
        shim!(class "Ljava/security/KeyPair;" flags (ACC_FINAL) fields {
            privateKey: "Ljava/security/PrivateKey;";
            publicKey: "Ljava/security/PublicKey;";
        }),
        shim!(interface "Ljava/security/PrivateKey;" extends ["Ljava/security/Key;"]),
        shim!(interface "Ljava/security/PublicKey;" extends ["Ljava/security/Key;"]),
        shim!(interface "Ljava/security/interfaces/ECPublicKey;" extends ["Ljava/security/PublicKey;"]),
        shim!(class "Lorg/dexvm/security/P256PrivateKey;" implements ["Ljava/security/interfaces/ECPrivateKey;"] flags (ACC_FINAL)),
        shim!(class "Lorg/dexvm/security/P256PublicKey;" implements ["Ljava/security/interfaces/ECPublicKey;"] flags (ACC_FINAL)),
        shim!(class "Ljava/security/Signature;"),
        shim!(class "Ljava/security/spec/ECGenParameterSpec;" implements ["Ljava/security/spec/AlgorithmParameterSpec;"] fields { name: "Ljava/lang/String;"; }),
        shim!(class "Ljava/security/Security;" flags (ACC_FINAL)),
        shim!(class "Ljava/security/Provider;" flags (ACC_ABSTRACT)),
        shim!(interface "Ljava/security/interfaces/ECPrivateKey;" extends ["Ljava/security/PrivateKey;"]),
        shim!(interface "Ljava/security/spec/ECField;"),
        shim!(class "Ljava/security/spec/ECPoint;" fields {
            x: "Ljava/math/BigInteger;";
            y: "Ljava/math/BigInteger;";
        }),
        shim!(class "Ljava/security/spec/ECFieldFp;" implements ["Ljava/security/spec/ECField;"] fields { p: "Ljava/math/BigInteger;"; }),
        shim!(class "Ljava/security/spec/EllipticCurve;" fields {
            field: "Ljava/security/spec/ECField;";
            a: "Ljava/math/BigInteger;";
            b: "Ljava/math/BigInteger;";
        }),
        shim!(class "Ljava/security/spec/ECParameterSpec;" implements ["Ljava/security/spec/AlgorithmParameterSpec;"] fields {
            curve: "Ljava/security/spec/EllipticCurve;";
            generator: "Ljava/security/spec/ECPoint;";
            order: "Ljava/math/BigInteger;";
            cofactor: int;
        }),
        shim!(class "Ljava/security/spec/ECPrivateKeySpec;" implements ["Ljava/security/spec/KeySpec;"] fields {
            value: "Ljava/math/BigInteger;";
            params: "Ljava/security/spec/ECParameterSpec;";
        }),
        shim!(class "Ljava/security/spec/ECPublicKeySpec;" implements ["Ljava/security/spec/KeySpec;"] fields {
            value: "Ljava/security/spec/ECPoint;";
            params: "Ljava/security/spec/ECParameterSpec;";
        }),
        shim!(interface "Ljava/security/spec/KeySpec;"),
        shim!(class "Ljava/security/GeneralSecurityException;" extends "Ljava/lang/Exception;"),
        shim!(class "Ljava/security/NoSuchAlgorithmException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/NoSuchProviderException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/InvalidAlgorithmParameterException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/InvalidKeyException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/cert/CertificateFactory;"),
        shim!(class "Ljava/security/cert/Certificate;" flags (ACC_ABSTRACT)),
        shim!(class "Ljava/security/cert/X509Certificate;" extends "Ljava/security/cert/Certificate;" fields { encoded: "[B"; }),
        shim!(class "Ljava/security/cert/CertificateException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/KeyStoreException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/KeyStore;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/security/KeyStore$LoadStoreParameter;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Landroid/security/keystore/KeyGenParameterSpec$Builder;" flags (ACC_PUBLIC | ACC_FINAL) fields {
            alias: "Ljava/lang/String;";
            purposes: int;
            authenticationRequired: boolean;
            algorithm: "Ljava/security/spec/AlgorithmParameterSpec;";
            digests: "[Ljava/lang/String;";
            challenge: "[B";
            includeDeviceProperties: boolean;
            strongBox: boolean;
        }),
        shim!(class "Landroid/security/keystore/KeyGenParameterSpec;" flags (ACC_PUBLIC | ACC_FINAL) fields {
            alias: "Ljava/lang/String;";
            purposes: int;
            authenticationRequired: boolean;
        }),
        shim!(class "Ljava/lang/SecurityManager;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/security/AccessControlContext;" flags (ACC_PUBLIC | ACC_FINAL)),
        shim!(class "Ljava/security/Permission;" flags (ACC_PUBLIC | ACC_ABSTRACT)),
        shim!(class "Ljava/util/concurrent/locks/StampedLock;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/beans/PropertyChangeListener;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/beans/PropertyChangeEvent;" extends "Ljava/util/EventObject;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/util/EventObject;" flags (ACC_PUBLIC)),
        shim!(class "Lorg/chromium/support_lib_glue/SupportLibReflectionUtil;" flags (ACC_PUBLIC | ACC_FINAL)),
        shim!(class "Ljava/security/SignatureException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/spec/InvalidKeySpecException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/KeyPairGenerator;"),
        shim!(class "Ljava/security/MessageDigestSpi;"),
        shim!(class "Ljava/security/spec/PKCS8EncodedKeySpec;" extends "Ljava/security/spec/EncodedKeySpec;" implements ["Ljava/security/spec/KeySpec;"] fields { encodedKey: "[B"; }),
        shim!(class "Ljava/security/spec/RSAKeyGenParameterSpec;"),
        shim!(class "Ljava/security/spec/EncodedKeySpec;" implements ["Ljava/security/spec/KeySpec;"] flags (ACC_ABSTRACT)),
        shim!(class "Ljava/security/spec/X509EncodedKeySpec;" extends "Ljava/security/spec/EncodedKeySpec;" fields { encodedKey: "[B"; }),
        shim!(class "Lorg/dexvm/security/RsaPublicKey;" implements ["Ljava/security/PublicKey;"] flags (ACC_FINAL)),
        shim!(class "Ljava/lang/Runtime;"),
        shim!(class "Ljava/lang/StringBuffer;" implements ["Ljava/io/Serializable;", "Ljava/lang/CharSequence;", "Ljava/lang/Appendable;"]),
        shim!(class "Ljava/lang/ThreadLocal;"),
        shim!(class "Ljava/lang/reflect/Array;"),
        shim!(class "Ljava/lang/reflect/Method;" extends "Ljava/lang/reflect/AccessibleObject;" implements ["Ljava/lang/reflect/Member;"]),
        shim!(class "Ljava/util/concurrent/atomic/AtomicReference;"),
        shim!(class "Ljava/util/concurrent/atomic/AtomicReferenceArray;"),
        shim!(class "Ljava/text/DecimalFormat;"),
        shim!(class "Ljava/text/DecimalFormatSymbols;"),
        shim!(class "Ljava/text/Format;"),
        shim!(class "Ljava/text/Normalizer;"),
        shim!(class "Ljava/text/Normalizer$Form;" statics {
            "NFC" => Lazy(native::lazy_form_nfc);
            "NFD" => Lazy(native::lazy_form_nfd);
            "NFKC" => Lazy(native::lazy_form_nfkc);
            "NFKD" => Lazy(native::lazy_form_nfkd);
        }),
        shim!(class "Ljava/text/StringCharacterIterator;"),
        shim!(class "Ljavax/crypto/CipherInputStream;"),
        shim!(class "Ljavax/crypto/Mac;"),
        shim!(class "Ljavax/crypto/KeyAgreement;" fields {
            privateKey: "Ljava/security/PrivateKey;";
            peerKey: "Ljava/security/PublicKey;";
        }),
        shim!(class "Ljavax/crypto/SecretKeyFactory;"),
        shim!(class "Ljavax/crypto/ShortBufferException;" extends "Ljava/lang/Exception;"),
        shim!(class "Ljavax/crypto/spec/OAEPParameterSpec;"),
        shim!(class "Ljavax/crypto/spec/PBEKeySpec;" implements ["Ljava/security/spec/KeySpec;"]),
        // audit gap shim classes (plain)
        shim!(class "Lorg/json/JSONTokener;"),
        shim!(class "Lorg/json/JSONArray;"),
        shim!(class "Lorg/json/JSONObject;" statics {
            "NULL": "Ljava/lang/Object;" => Lazy(native::lazy_json_null);
        }),
        shim!(class "Lorg/json/JSONObject$Null;"),
        shim!(class "Lorg/json/JSONException;" extends "Ljava/lang/Exception;"),
        shim!(class "Lapp/cash/quickjs/QuickJs;"),
        shim!(class "Ljavax/net/ssl/HostnameVerifier;" flags (ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljavax/net/ssl/TrustManager;" flags (ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljavax/net/ssl/X509TrustManager;" implements ["Ljavax/net/ssl/TrustManager;"] flags (ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)),
    }
    feature = "java" => {
        shim!(class "Ljavax/net/ssl/KeyManagerFactory;"),
        shim!(class "Lorg/dexvm/security/TlsKeyManager;" implements ["Ljavax/net/ssl/KeyManager;"] flags (ACC_FINAL)),
        shim!(class "Lorg/dexvm/security/SystemTrustManager;" implements ["Ljavax/net/ssl/X509TrustManager;"] flags (ACC_FINAL)),
        shim!(class "Lorg/dexvm/security/RsaPrivateKey;" implements ["Ljava/security/PrivateKey;"] flags (ACC_FINAL)),
        shim!(class "Ljava/security/UnrecoverableKeyException;" extends "Ljava/security/GeneralSecurityException;"),
    }
    all() => {
        shim!(class "Ljavax/net/ssl/SSLContext;"),
        shim!(class "Ljavax/net/ssl/SSLSocketFactory;"),
    }
};
