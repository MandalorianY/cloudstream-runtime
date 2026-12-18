//! Kotlin serialization and protobuf shim declarations.

use super::*;

pub(super) const CORE: &[ShimDef] = shim_classes! {
    feature = "serialization" => {
        // kotlinx.serialization JSON pipeline
        shim!(class "Lkotlinx/serialization/json/Json;" implements ["Ljava/io/Serializable;"] statics {
            "Default": "Lkotlinx/serialization/json/Json$Default;" => Lazy(native::lazy_json_default);
        }),
        shim!(class "Lkotlinx/serialization/json/JsonElement;" implements ["Ljava/io/Serializable;"] flags (ACC_ABSTRACT) statics {
            "Companion": "Lkotlinx/serialization/json/JsonElement$Companion;" => Lazy(native::lazy_json_element_companion);
        }),
        shim!(class "Lkotlinx/serialization/json/JsonElement$Companion;"),
        shim!(class "Lkotlinx/serialization/json/JsonObject;" extends "Lkotlinx/serialization/json/JsonElement;" statics {
            "Companion": "Lkotlinx/serialization/json/JsonObject$Companion;" => Lazy(native::lazy_json_object_companion);
        }),
        shim!(class "Lkotlinx/serialization/json/JsonObject$Companion;"),
        shim!(class "Lkotlinx/serialization/json/JsonArray;" extends "Lkotlinx/serialization/json/JsonElement;"),
        shim!(class "Lkotlinx/serialization/json/JsonPrimitive;" extends "Lkotlinx/serialization/json/JsonElement;" flags (ACC_ABSTRACT)),
        shim!(class "Lkotlinx/serialization/json/JsonNull;" extends "Lkotlinx/serialization/json/JsonPrimitive;"),
        shim!(class "Lkotlinx/serialization/json/JsonLiteral;" extends "Lkotlinx/serialization/json/JsonPrimitive;"),
        shim!(interface "Lkotlinx/serialization/SerializationStrategy;"),
        shim!(interface "Lkotlinx/serialization/DeserializationStrategy;"),
        shim!(interface "Lkotlinx/serialization/KSerializer;" extends ["Lkotlinx/serialization/SerializationStrategy;", "Lkotlinx/serialization/DeserializationStrategy;"]),
        shim!(interface "Lkotlinx/serialization/encoding/Decoder;"),
        shim!(interface "Lkotlinx/serialization/encoding/CompositeDecoder;" extends ["Lkotlinx/serialization/encoding/Decoder;"]),
        shim!(interface "Lkotlinx/serialization/encoding/Encoder;"),
        shim!(interface "Lkotlinx/serialization/encoding/CompositeEncoder;" extends ["Lkotlinx/serialization/encoding/Encoder;"]),
        shim!(interface "Lkotlinx/serialization/json/JsonDecoder;" extends ["Lkotlinx/serialization/encoding/Decoder;"]),
        shim!(interface "Lkotlinx/serialization/descriptors/SerialDescriptor;"),
        shim!(interface "Lkotlinx/serialization/internal/GeneratedSerializer;" extends ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;" implements ["Lkotlinx/serialization/descriptors/SerialDescriptor;"]),
        shim!(class "Lkotlinx/serialization/internal/ArrayListSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/json/okio/OkioStreamsKt;"),
        shim!(class "Lkotlinx/serialization/builtins/BuiltinSerializersKt;"),
        shim!(class "Lkotlinx/serialization/internal/PluginExceptionsKt;"),
        shim!(class "Lkotlinx/serialization/internal/SerializationConstructorMarker;" flags (ACC_FINAL)),
        primitive_serializer!(Boolean),
        shim!(class "Lkotlinx/serialization/json/JsonElementSerializer;" implements ["Lkotlinx/serialization/KSerializer;"] statics {
            "INSTANCE" => Lazy(native::lazy_json_element_serializer);
        }),
        primitive_serializer!(String),
        primitive_serializer!(Int),
        primitive_serializer!(Long),
        primitive_serializer!(Float),
        primitive_serializer!(Double),
    }
};

pub(super) const STREAMING: &[ShimDef] = shim_classes! {
    feature = "serialization" => {
        shim!(class "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;" implements ["Lkotlinx/serialization/json/JsonDecoder;", "Lkotlinx/serialization/encoding/CompositeDecoder;"]),
        shim!(class "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;" implements ["Lkotlinx/serialization/encoding/Encoder;", "Lkotlinx/serialization/encoding/CompositeEncoder;"]),
        shim!(class "Lkotlinx/serialization/UnknownFieldException;" extends "Ljava/lang/IllegalArgumentException;"),
    }
};

pub(super) const FORMATS: &[ShimDef] = shim_classes! {
    feature = "serialization" => {
        shim!(interface "Lkotlinx/serialization/BinaryFormat;"),
        shim!(class "Lkotlinx/serialization/ContextualSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/PolymorphicSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/internal/EnumSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/SealedClassSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/SerializationException;" extends "Ljava/lang/IllegalArgumentException;"),
        shim!(class "Lkotlinx/serialization/json/internal/JsonException;" extends "Lkotlinx/serialization/SerializationException;"),
        shim!(class "Lkotlinx/serialization/json/internal/JsonDecodingException;" extends "Lkotlinx/serialization/json/internal/JsonException;"),
        shim!(class "Lkotlinx/serialization/descriptors/SerialDescriptorsKt;"),
        shim!(class "Lkotlinx/serialization/internal/EnumsKt;"),
        shim!(class "Lkotlinx/serialization/internal/InlineClassDescriptor;"),
        shim!(class "Lkotlinx/serialization/internal/LinkedHashMapSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/internal/LinkedHashSetSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/internal/ObjectSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/internal/PairSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/internal/ReferenceArraySerializer;"),
        shim!(class "Lkotlinx/serialization/json/Json$Default;" extends "Lkotlinx/serialization/json/Json;"),
        shim!(class "Lkotlinx/serialization/json/JsonArray$Companion;"),
        shim!(class "Lkotlinx/serialization/json/JsonArrayBuilder;"),
        shim!(class "Lkotlinx/serialization/json/JsonBuilder;"),
        shim!(interface "Lkotlinx/serialization/json/JsonClassDiscriminator;"),
        shim!(class "Lkotlinx/serialization/json/JsonKt;"),
        shim!(interface "Lkotlinx/serialization/json/JsonNames;"),
        shim!(class "Lkotlinx/serialization/json/JsonObject$Companion;"),
        shim!(class "Lkotlinx/serialization/json/JsonTransformingSerializer;"),
        shim!(class "Lkotlinx/serialization/json/JvmStreamsKt;"),
        shim!(class "Lkotlinx/serialization/modules/PolymorphicModuleBuilder;"),
        shim!(class "Lkotlinx/serialization/modules/SerializersModuleBuilder;"),
        shim!(class "Lkotlinx/serialization/modules/SerializersModule;"),
        shim!(class "Lkotlinx/serialization/modules/SerializersModuleKt;"),
        shim!(interface "Lkotlinx/serialization/protobuf/ProtoNumber;"),
        shim!(class "Lkotlinx/serialization/protobuf/ProtoBuf;" implements ["Lkotlinx/serialization/BinaryFormat;"]),
        shim!(class "Lkotlinx/serialization/protobuf/ProtoBuf$Companion;" implements ["Lkotlinx/serialization/BinaryFormat;"]),
        // Composite decoder for the protobuf wire format. Methods are provided
        // by `native::proto::PROTO_TABLE`; declaring the Decoder/CompositeDecoder
        // interfaces lets interface-dispatch reach them.
        shim!(class "Lkotlinx/serialization/protobuf/ProtoDecoder;" implements ["Lkotlinx/serialization/encoding/Decoder;", "Lkotlinx/serialization/encoding/CompositeDecoder;"]),
    }
};
