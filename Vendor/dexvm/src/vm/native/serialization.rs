//! kotlinx.serialization host implementation: a small JSON parser producing
//! the `JsonElement` tree, plus the decoder / descriptor natives that the
//! extension's generated serializers (real dex bytecode, e.g. `Lg.deserialize`
//! and `Lg.serialize`) drive to decode and encode cached filter lists.
//!
//! The `JsonElement` tree is represented by [`JsonVal`]; each tree node is a
//! host object of class `JsonObject` / `JsonArray` / `JsonPrimitive` /
//! `JsonNull`. Decoding runs the *real* dex deserializers over a
//! `StreamingJsonDecoder` host object, so the result obeys the extension's
//! own serializer bytecode.

use super::*;

mod parser;
pub(crate) use parser::parse_json;
use parser::parse_json_options;

mod elements;
use elements::{
    alloc_json_node, invoke_function1, json_array_add_all_strings, json_array_add_json_object,
    json_array_add_string, json_array_builder_add, json_array_builder_build,
    json_array_builder_init, json_array_get, json_array_init, json_array_is_empty,
    json_array_iterator, json_array_size, json_builder_put_bool, json_builder_put_json_array,
    json_builder_put_json_object, json_builder_put_null, json_builder_put_number,
    json_builder_put_string, json_content_or_null, json_element_get_array, json_element_get_object,
    json_element_get_primitive, json_object_builder_build, json_object_builder_init,
    json_object_builder_put, json_object_contains_key, json_object_entry_set, json_object_get,
    json_object_init, json_object_is_empty, json_object_size, json_object_values,
    json_parse_to_element, json_primitive_content, json_primitive_is_string, jsonval_to_json,
    jsonval_to_string, summary_of,
};

mod descriptors;
pub(crate) use descriptors::{
    descriptor_add_element, descriptor_get_element_name, descriptor_get_elements_count,
    descriptor_get_serial_name, descriptor_init,
};
use descriptors::{
    descriptor_push_annotation, inline_class_descriptor_add_element, inline_class_descriptor_init,
    member_by_index, named_descriptor, new_descriptor, object_members,
};

mod dispatch;
#[cfg(feature = "proto")]
pub(crate) use dispatch::invoke_deserialize;
#[cfg(test)]
use dispatch::json_decoder;
use dispatch::{
    binary_format_decode_bytes, binary_format_encode_bytes, jvm_streams_decode, parse_for_json,
    run_serializer, run_serializer_encode,
};
pub(crate) use dispatch::{
    json_decode_from_json_element, json_decode_from_string, json_element_companion_serializer,
    json_encode_to_json_element, json_encode_to_string, lazy_json_default,
    lazy_json_element_companion, lazy_json_object_companion, okio_decode_from_buffered_source,
    okio_encode_to_buffered_sink,
};

mod decode;
pub(crate) use decode::{
    dec_begin_structure, dec_decode_bool_element, dec_decode_collection_size,
    dec_decode_double_element, dec_decode_element_index, dec_decode_float_element, dec_decode_int,
    dec_decode_int_element, dec_decode_json_element, dec_decode_nullable_serializable_element,
    dec_decode_sequentially, dec_decode_serializable_element, dec_decode_string_element,
    dec_end_structure,
};
use decode::{decimal_value, decode_double, decode_float, decode_integral_member, decoder_value};

mod encode;
pub(crate) use encode::{
    builtin_get_nullable, enc_begin_structure, enc_encode_nullable_serializable_element,
    enc_encode_serializable_element, lazy_json_element_serializer, lazy_primitive_serializer,
};
use encode::{encode_number, encode_number_member, encoder_push_member, encoder_set_value};

mod serializers;
use serializers::{
    array_list_serializer_descriptor, decode_map, decode_primitive, enum_serializer_create,
    enum_serializer_descriptor, enum_serializer_deserialize, enum_serializer_init,
    json_element_serializer_marker, json_names_names, linked_hash_map_deserialize,
    linked_hash_map_init, list_serializer, map_serializer, primitive_serializer_deserialize,
    serializer_opaque_init, string_serializer_of,
};
pub(crate) use serializers::{array_list_serializer_deserialize, array_list_serializer_init};

mod modules;
use modules::{
    json_builder_set_serializers_module, json_get_serializers_module, polymorphic_deserialize,
    polymorphic_get_descriptor, polymorphic_module_builder_build_to,
    polymorphic_module_builder_default_deserializer, polymorphic_module_builder_init,
    polymorphic_module_builder_subclass, polymorphic_serializer_init, serializers_module_alloc,
    serializers_module_builder_build, serializers_module_builder_init, serializers_module_plus,
};

mod configuration;
use configuration::{
    json_builder_default, json_builder_lenient, json_builder_set, json_builder_trailing,
    json_class_discriminator, proto_number_number,
};

mod primitives;
use primitives::{
    JsonNumber, NumberMode, json_number, json_number_or_null, json_primitive_bool,
    json_primitive_bool_or_null, json_primitive_of_bool, json_primitive_of_number,
};

pub(crate) const SERIALIZATION_TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlinx/serialization/json/Json;"]
        instance "parseToJsonElement" "(Ljava/lang/String;)Lkotlinx/serialization/json/JsonElement;" => json_parse_to_element;
        instance "getSerializersModule" "()Lkotlinx/serialization/modules/SerializersModule;" => json_get_serializers_module;
    ["Lkotlinx/serialization/json/JsonPrimitive;"] instance "getContent" "()Ljava/lang/String;" => json_primitive_content;
    ["Lkotlinx/serialization/json/JsonElementKt;"]
        static "getJsonPrimitive" "(Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonPrimitive;" => json_element_get_primitive;
        static "getJsonArray" "(Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonArray;" => json_element_get_array;
        static "getJsonObject" "(Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonObject;" => json_element_get_object;
    ["Lkotlinx/serialization/json/JsonObject;"]
        instance "get" "(Ljava/lang/Object;)Ljava/lang/Object;" => json_object_get;
        instance "<init>" "(Ljava/util/Map;)V" => json_object_init;
        instance "containsKey" "(Ljava/lang/Object;)Z" => json_object_contains_key;
    ["Lkotlinx/serialization/json/JsonObjectBuilder;"]
        instance "<init>" "()V" => json_object_builder_init;
        instance "build" "()Lkotlinx/serialization/json/JsonObject;" => json_object_builder_build;
        instance "put" "(Ljava/lang/String;Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonElement;" => json_object_builder_put;
    ["Lkotlinx/serialization/json/JsonElementBuildersKt;"]
        static "put" "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Ljava/lang/String;)Lkotlinx/serialization/json/JsonElement;" => json_builder_put_string;
        static "put" "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Ljava/lang/Number;)Lkotlinx/serialization/json/JsonElement;" => json_builder_put_number;
    ["Lkotlinx/serialization/json/JsonElementKt;"]
        static "JsonPrimitive" "(Ljava/lang/String;)Lkotlinx/serialization/json/JsonPrimitive;" => |vm, args| {
            let value = jstr(vm, args[0])?;
            alloc_json_node(vm, JsonVal::Str(value))
        };
        static "getContentOrNull" "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/String;" => json_content_or_null;
    ["Lkotlinx/serialization/json/JsonPrimitive;"] instance "isString" "()Z" => json_primitive_is_string;
    ["Lkotlinx/serialization/json/JsonArray;"]
        instance "<init>" "(Ljava/util/List;)V" => json_array_init;
        instance "get" ["(I)Lkotlinx/serialization/json/JsonElement;", "(I)Ljava/lang/Object;"] => json_array_get;
        instance "size" "()I" => json_array_size;
        instance "iterator" "()Ljava/util/Iterator;" => json_array_iterator;
    ["Lkotlinx/serialization/json/JsonObject;"] instance "values" "()Ljava/util/Collection;" => json_object_values;
    ["Lkotlinx/serialization/json/Json;"]
        instance "decodeFromJsonElement" "(Lkotlinx/serialization/DeserializationStrategy;Lkotlinx/serialization/json/JsonElement;)Ljava/lang/Object;" => json_decode_from_json_element;
        instance "decodeFromString" "(Lkotlinx/serialization/DeserializationStrategy;Ljava/lang/String;)Ljava/lang/Object;" => json_decode_from_string;
        instance "encodeToString" "(Lkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)Ljava/lang/String;" => json_encode_to_string;
        instance "encodeToJsonElement" "(Lkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)Lkotlinx/serialization/json/JsonElement;" => json_encode_to_json_element;
    ["Lkotlinx/serialization/json/JsonElement$Companion;"]
        instance "serializer" "()Lkotlinx/serialization/KSerializer;" => json_element_companion_serializer;
    ["Lkotlinx/serialization/json/okio/OkioStreamsKt;"]
        static "decodeFromBufferedSource" "(Lkotlinx/serialization/json/Json;Lkotlinx/serialization/DeserializationStrategy;Lokio/BufferedSource;)Ljava/lang/Object;" => okio_decode_from_buffered_source;
        static "encodeToBufferedSink" "(Lkotlinx/serialization/json/Json;Lkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;Lokio/BufferedSink;)V" => okio_encode_to_buffered_sink;
    ["Lkotlinx/serialization/builtins/BuiltinSerializersKt;"]
        static "getNullable" "(Lkotlinx/serialization/KSerializer;)Lkotlinx/serialization/KSerializer;" => builtin_get_nullable;
    ["Lkotlinx/serialization/internal/PluginExceptionsKt;"]
        static "throwMissingFieldException" "(IILkotlinx/serialization/descriptors/SerialDescriptor;)V" =>
            |vm, _args| Err(iae(vm, "required serialized field is missing"));
    ["Lkotlinx/serialization/json/internal/StreamingJsonEncoder;"]
        instance "beginStructure" "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/CompositeEncoder;" => enc_begin_structure;
        instance "encodeStringElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILjava/lang/String;)V" => |vm, args| {
            let value = jstr(vm, args[3])?;
            encoder_push_member(vm, args, JsonVal::Str(value))
        };
        instance "encodeIntElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;II)V" => encode_number_member::<i32>;
        instance "encodeLongElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;IJ)V" => encode_number_member::<i64>;
        instance "encodeBooleanElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;IZ)V" =>
            |vm, args| encoder_push_member(vm, args, JsonVal::Bool(bool_of(vm, args[3])));
        instance "encodeFloatElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;IF)V" => encode_number_member::<f32>;
        instance "encodeDoubleElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;ID)V" => encode_number_member::<f64>;
        instance "encodeSerializableElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)V" => enc_encode_serializable_element;
        instance "encodeNullableSerializableElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)V" => enc_encode_nullable_serializable_element;
        instance "shouldEncodeElementDefault" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Z" => return_int::<1>;
        instance "endStructure" "(Lkotlinx/serialization/descriptors/SerialDescriptor;)V" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::JsonEncoder { value, elements });
            *value = Some(JsonVal::Object(std::mem::take(elements)));
            Ok(JValue::Null)
        };
        instance "encodeString" "(Ljava/lang/String;)V" => |vm, args| {
            let value = jstr(vm, args[1])?;
            encoder_set_value(vm, args[0], JsonVal::Str(value))
        };
        instance "encodeInt" "(I)V" => encode_number::<i32>;
        instance "encodeLong" "(J)V" => encode_number::<i64>;
        instance "encodeBoolean" "(Z)V" => |vm, args| encoder_set_value(vm, args[0], JsonVal::Bool(bool_of(vm, args[1])));
        instance "encodeFloat" "(F)V" => encode_number::<f32>;
        instance "encodeDouble" "(D)V" => encode_number::<f64>;
    ["Lkotlinx/serialization/json/internal/StreamingJsonDecoder;"]
        instance "beginStructure" "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/CompositeDecoder;" => dec_begin_structure;
        instance "decodeSequentially" "()Z" => dec_decode_sequentially;
        instance "decodeElementIndex" "(Lkotlinx/serialization/descriptors/SerialDescriptor;)I" => dec_decode_element_index;
        instance "decodeStringElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Ljava/lang/String;" => dec_decode_string_element;
        instance "decodeIntElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)I" => dec_decode_int_element;
        instance "decodeLongElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)J" => decode_integral_member::<i64>;
        instance "decodeFloatElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)F" => dec_decode_float_element;
        instance "decodeDoubleElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)D" => dec_decode_double_element;
        instance "decodeBooleanElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Z" => dec_decode_bool_element;
        instance "decodeCollectionSize" "(Lkotlinx/serialization/descriptors/SerialDescriptor;)I" => dec_decode_collection_size;
        instance "decodeSerializableElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;" => dec_decode_serializable_element;
        instance "decodeNullableSerializableElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;" => dec_decode_nullable_serializable_element;
        instance "endStructure" "(Lkotlinx/serialization/descriptors/SerialDescriptor;)V" => dec_end_structure;
        instance "decodeJsonElement" "()Lkotlinx/serialization/json/JsonElement;" => dec_decode_json_element;
        instance "decodeString" "()Ljava/lang/String;" => |vm, args| {
            let text = decoder_value(vm, args[0])?.map(jsonval_to_string).unwrap_or_default();
            Ok(new_str(vm, &text))
        };
        instance "decodeInt" "()I" => dec_decode_int;
        instance "decodeFloat" "()F" => |vm, args| {
            let value = decoder_value(vm, args[0])?.and_then(decimal_value);
            decode_float(vm, value)
        };
        instance "decodeDouble" "()D" => |vm, args| {
            let value = decoder_value(vm, args[0])?.and_then(decimal_value);
            decode_double(vm, value)
        };
    ["Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;"]
        instance "<init>" "(Ljava/lang/String;Lkotlinx/serialization/internal/GeneratedSerializer;I)V" => descriptor_init;
        instance "addElement" "(Ljava/lang/String;Z)V" => descriptor_add_element;
        instance "getElementName" "(I)Ljava/lang/String;" => descriptor_get_element_name;
        instance "getElementsCount" "()I" => descriptor_get_elements_count;
        instance "getSerialName" "()Ljava/lang/String;" => descriptor_get_serial_name;
        instance "pushAnnotation" "(Ljava/lang/annotation/Annotation;)V" => descriptor_push_annotation;
    ["Lkotlinx/serialization/internal/ArrayListSerializer;"]
        instance "<init>" "(Lkotlinx/serialization/KSerializer;)V" => array_list_serializer_init;
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => array_list_serializer_deserialize;
    ["Lkotlinx/serialization/UnknownFieldException;"] instance "<init>" "(I)V" => descriptor_init_placeholder;
    ["Lkotlinx/serialization/internal/LinkedHashMapSerializer;"]
        instance "<init>" "(Lkotlinx/serialization/KSerializer;Lkotlinx/serialization/KSerializer;)V" => linked_hash_map_init;
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => linked_hash_map_deserialize;
    // Kotlin's default for a generated serializer with no type parameters.
    // Generic guest serializers override this method with their actual types.
    ["Lkotlinx/serialization/internal/GeneratedSerializer;"]
        instance "typeParametersSerializers" "()[Lkotlinx/serialization/KSerializer;" => |vm, _| alloc_empty_arr(vm, "Lkotlinx/serialization/KSerializer;");
    ["Lkotlinx/serialization/internal/BooleanSerializer;"]
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => primitive_serializer_deserialize;
    ["Lkotlinx/serialization/internal/StringSerializer;"]
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => primitive_serializer_deserialize;
    ["Lkotlinx/serialization/internal/IntSerializer;"]
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => primitive_serializer_deserialize;
    ["Lkotlinx/serialization/internal/LongSerializer;"]
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => primitive_serializer_deserialize;
    ["Lkotlinx/serialization/internal/FloatSerializer;"]
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => primitive_serializer_deserialize;
    ["Lkotlinx/serialization/internal/DoubleSerializer;"]
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => primitive_serializer_deserialize;
    ["Lkotlinx/serialization/internal/LinkedHashMapSerializer;"]
        instance "getDescriptor" "()Lkotlinx/serialization/descriptors/SerialDescriptor;" =>
            |vm, _| new_descriptor(vm, "LinkedHashMap".into());
    ["Lkotlinx/serialization/json/JsonObject$Companion;"]
        instance "serializer" "()Lkotlinx/serialization/KSerializer;" => json_element_serializer_marker;
    ["Lkotlinx/serialization/json/JsonArray$Companion;"]
        instance "serializer" "()Lkotlinx/serialization/KSerializer;" => json_element_serializer_marker;
    ["Lkotlinx/serialization/json/JsonNames;"] instance "names" "()[Ljava/lang/String;" => json_names_names;
    ["Lkotlinx/serialization/BinaryFormat;"]
        instance "getSerializersModule" "()Lkotlinx/serialization/modules/SerializersModule;" => serializers_module_alloc;
        instance "decodeFromByteArray" "(Lkotlinx/serialization/DeserializationStrategy;[B)Ljava/lang/Object;" => binary_format_decode_bytes;
        instance "encodeToByteArray" "(Lkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)[B" => binary_format_encode_bytes;
    ["Lkotlinx/serialization/json/JsonTransformingSerializer;"]
        instance "<init>" "(Lkotlinx/serialization/KSerializer;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/internal/PairSerializer;"]
        instance "<init>" "(Lkotlinx/serialization/KSerializer;Lkotlinx/serialization/KSerializer;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/json/JsonArrayBuilder;"]
        instance "<init>" "()V" => json_array_builder_init;
        instance "build" "()Lkotlinx/serialization/json/JsonArray;" => json_array_builder_build;
        instance "add" "(Lkotlinx/serialization/json/JsonElement;)Z" => json_array_builder_add;
    ["Lkotlinx/serialization/protobuf/ProtoNumber;"] instance "number" "()I" => proto_number_number;
    ["Lkotlinx/serialization/internal/ReferenceArraySerializer;"]
        instance "<init>" "(Lkotlin/reflect/KClass;Lkotlinx/serialization/KSerializer;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/json/JsonKt;"]
        static "Json$default" "(Lkotlinx/serialization/json/Json;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Lkotlinx/serialization/json/Json;" => json_builder_default;
    ["Lkotlinx/serialization/json/JsonBuilder;"]
        instance "setIgnoreUnknownKeys" "(Z)V" => json_builder_set;
        instance "setLenient" "(Z)V" => json_builder_lenient;
        instance "setEncodeDefaults" "(Z)V" => json_builder_set;
        instance "setExplicitNulls" "(Z)V" => json_builder_set;
        instance "setSerializersModule" "(Lkotlinx/serialization/modules/SerializersModule;)V" => json_builder_set_serializers_module;
        instance "setAllowSpecialFloatingPointValues" "(Z)V" => json_builder_set;
        instance "setPrettyPrint" "(Z)V" => json_builder_set;
        instance "setAllowTrailingComma" "(Z)V" => json_builder_trailing;
        instance "setUseArrayPolymorphism" "(Z)V" => json_builder_set;
        instance "getSerializersModule" "()Lkotlinx/serialization/modules/SerializersModule;" => serializers_module_alloc;
    ["Lkotlinx/serialization/json/JvmStreamsKt;"]
        static "decodeFromStream" "(Lkotlinx/serialization/json/Json;Lkotlinx/serialization/DeserializationStrategy;Ljava/io/InputStream;)Ljava/lang/Object;" => jvm_streams_decode;
    ["Lkotlinx/serialization/descriptors/SerialDescriptorsKt;"]
        static "PrimitiveSerialDescriptor" "(Ljava/lang/String;Lkotlinx/serialization/descriptors/PrimitiveKind;)Lkotlinx/serialization/descriptors/SerialDescriptor;" => named_descriptor;
        static "buildClassSerialDescriptor$default" "(Ljava/lang/String;[Lkotlinx/serialization/descriptors/SerialDescriptor;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Lkotlinx/serialization/descriptors/SerialDescriptor;" => named_descriptor;
    ["Lkotlinx/serialization/SealedClassSerializer;"]
        instance "<init>" "(Ljava/lang/String;Lkotlin/reflect/KClass;[Lkotlin/reflect/KClass;[Lkotlinx/serialization/KSerializer;[Ljava/lang/annotation/Annotation;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/internal/ObjectSerializer;"]
        instance "<init>" "(Ljava/lang/String;Ljava/lang/Object;[Ljava/lang/annotation/Annotation;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/internal/EnumsKt;"]
        static "createSimpleEnumSerializer" "(Ljava/lang/String;[Ljava/lang/Enum;)Lkotlinx/serialization/KSerializer;" => enum_serializer_create;
    ["Lkotlinx/serialization/internal/EnumSerializer;"]
        instance "<init>" "(Ljava/lang/String;[Ljava/lang/Enum;)V" => enum_serializer_init;
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => enum_serializer_deserialize;
        instance "getDescriptor" "()Lkotlinx/serialization/descriptors/SerialDescriptor;" => enum_serializer_descriptor;
    ["Lkotlinx/serialization/internal/EnumsKt;"]
        static "createAnnotatedEnumSerializer" "(Ljava/lang/String;[Ljava/lang/Enum;[Ljava/lang/String;[[Ljava/lang/annotation/Annotation;[Ljava/lang/annotation/Annotation;)Lkotlinx/serialization/KSerializer;" => enum_serializer_create;
    ["Lkotlinx/serialization/internal/LinkedHashSetSerializer;"]
        instance "<init>" "(Lkotlinx/serialization/KSerializer;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/modules/PolymorphicModuleBuilder;"]
        instance "<init>" "(Lkotlin/reflect/KClass;Lkotlinx/serialization/KSerializer;)V" => polymorphic_module_builder_init;
        instance "subclass" "(Lkotlin/reflect/KClass;Lkotlinx/serialization/KSerializer;)V" => polymorphic_module_builder_subclass;
        instance "buildTo" "(Lkotlinx/serialization/modules/SerializersModuleBuilder;)V" => polymorphic_module_builder_build_to;
        instance "defaultDeserializer" "(Lkotlin/jvm/functions/Function1;)V" => polymorphic_module_builder_default_deserializer;
    ["Lkotlinx/serialization/ContextualSerializer;"]
        instance "<init>" "(Lkotlin/reflect/KClass;Lkotlinx/serialization/KSerializer;[Lkotlinx/serialization/KSerializer;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/json/Json$Default;"]
        instance "parseToJsonElement" "(Ljava/lang/String;)Lkotlinx/serialization/json/JsonElement;" => json_parse_to_element;
    ["Lkotlinx/serialization/modules/SerializersModuleBuilder;"]
        instance "<init>" "()V" => serializers_module_builder_init;
        instance "build" "()Lkotlinx/serialization/modules/SerializersModule;" => serializers_module_builder_build;
        instance "contextual" "(Lkotlin/reflect/KClass;Lkotlin/jvm/functions/Function1;)V" => json_builder_set;
    ["Lkotlinx/serialization/modules/SerializersModuleKt;"]
        static "plus" "(Lkotlinx/serialization/modules/SerializersModule;Lkotlinx/serialization/modules/SerializersModule;)Lkotlinx/serialization/modules/SerializersModule;" => serializers_module_plus;
    ["Lkotlinx/serialization/internal/InlineClassDescriptor;"]
        instance "<init>" "(Ljava/lang/String;Lkotlinx/serialization/internal/GeneratedSerializer;)V" => inline_class_descriptor_init;
        instance "addElement" "(Ljava/lang/String;Z)V" => inline_class_descriptor_add_element;
    ["Lkotlinx/serialization/PolymorphicSerializer;"]
        instance "<init>" "(Lkotlin/reflect/KClass;[Ljava/lang/annotation/Annotation;)V" => polymorphic_serializer_init;
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => polymorphic_deserialize;
        instance "getDescriptor" "()Lkotlinx/serialization/descriptors/SerialDescriptor;" => polymorphic_get_descriptor;
    ["Lkotlinx/serialization/SerializationException;"] instance "<init>" "(Ljava/lang/String;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/json/JsonClassDiscriminator;"] instance "discriminator" "()Ljava/lang/String;" => json_class_discriminator;
    ["Lkotlinx/serialization/json/JsonElementBuildersKt;"]
        static "putJsonObject" "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Lkotlin/jvm/functions/Function1;)Lkotlinx/serialization/json/JsonElement;" => json_builder_put_json_object;
        static "putJsonArray" "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Lkotlin/jvm/functions/Function1;)Lkotlinx/serialization/json/JsonElement;" => json_builder_put_json_array;
        static "add" "(Lkotlinx/serialization/json/JsonArrayBuilder;Ljava/lang/String;)Z" => json_array_add_string;
        static "addAllStrings" "(Lkotlinx/serialization/json/JsonArrayBuilder;Ljava/util/Collection;)Z" => json_array_add_all_strings;
        static "addJsonObject" "(Lkotlinx/serialization/json/JsonArrayBuilder;Lkotlin/jvm/functions/Function1;)Z" => json_array_add_json_object;
        static "put" "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Ljava/lang/Boolean;)Lkotlinx/serialization/json/JsonElement;" => json_builder_put_bool;
        static "put" "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Ljava/lang/Void;)Lkotlinx/serialization/json/JsonElement;" => json_builder_put_null;
    ["Lkotlinx/serialization/json/JsonElementKt;"]
        static "getInt" "(Lkotlinx/serialization/json/JsonPrimitive;)I" => json_number::<i32>;
        static "getIntOrNull" "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/Integer;" => json_number_or_null::<i32>;
        static "getLong" "(Lkotlinx/serialization/json/JsonPrimitive;)J" => json_number::<i64>;
        static "getLongOrNull" "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/Long;" => json_number_or_null::<i64>;
        static "getFloat" "(Lkotlinx/serialization/json/JsonPrimitive;)F" => json_number::<f32>;
        static "getFloatOrNull" "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/Float;" => json_number_or_null::<f32>;
        static "getDouble" "(Lkotlinx/serialization/json/JsonPrimitive;)D" => json_number::<f64>;
        static "getBoolean" "(Lkotlinx/serialization/json/JsonPrimitive;)Z" => json_primitive_bool;
        static "getBooleanOrNull" "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/Boolean;" => json_primitive_bool_or_null;
        static "JsonPrimitive" "(Ljava/lang/Boolean;)Lkotlinx/serialization/json/JsonPrimitive;" => json_primitive_of_bool;
        static "JsonPrimitive" "(Ljava/lang/Number;)Lkotlinx/serialization/json/JsonPrimitive;" => json_primitive_of_number;
    ["Lkotlinx/serialization/json/JsonObject;"]
        instance "entrySet" "()Ljava/util/Set;" => json_object_entry_set;
        instance "size" "()I" => json_object_size;
        instance "isEmpty" "()Z" => json_object_is_empty;
    ["Lkotlinx/serialization/json/JsonArray;"] instance "isEmpty" "()Z" => json_array_is_empty;
    ["Lkotlinx/serialization/internal/ArrayListSerializer;"]
        instance "getDescriptor" "()Lkotlinx/serialization/descriptors/SerialDescriptor;" => array_list_serializer_descriptor;
    ["Lkotlinx/serialization/builtins/BuiltinSerializersKt;"]
        static "ListSerializer" "(Lkotlinx/serialization/KSerializer;)Lkotlinx/serialization/KSerializer;" => list_serializer;
        static "MapSerializer" "(Lkotlinx/serialization/KSerializer;Lkotlinx/serialization/KSerializer;)Lkotlinx/serialization/KSerializer;" => map_serializer;
        static "serializer" "(Lkotlin/jvm/internal/StringCompanionObject;)Lkotlinx/serialization/KSerializer;" => string_serializer_of;
    ["Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;"]
        instance "pushClassAnnotation" "(Ljava/lang/annotation/Annotation;)V" => descriptor_push_annotation;
};

/// `UnknownFieldException.<init>(index)` — allocated but never thrown in the
/// sequential decode path.
pub(crate) fn descriptor_init_placeholder(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => n);
    let _ = n;
    Ok(JValue::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Context;

    #[test]
    fn numeric_getters_distinguish_nullable_and_primitive_coercion() {
        with_vm(|vm| {
            let yes = alloc_json_node(vm, JsonVal::Bool(true)).unwrap();
            assert_eq!(json_number::<i32>(vm, &[yes]).unwrap(), JValue::Int(1));
            assert_eq!(json_number::<f64>(vm, &[yes]).unwrap(), JValue::Double(0.0));
            assert_eq!(
                json_number_or_null::<i64>(vm, &[yes]).unwrap(),
                JValue::Null
            );
            let text = alloc_json_node(vm, JsonVal::Str(" 4294967297 ".into())).unwrap();
            let long = json_number_or_null::<i64>(vm, &[text]).unwrap();
            assert!(matches!(
                payload(vm, long),
                Some(Native::LongBox(4294967297))
            ));
            assert_eq!(
                json_number_or_null::<i32>(vm, &[text]).unwrap(),
                JValue::Null
            );
        });
    }

    #[test]
    fn member_codec_preserves_long_width_and_rejects_padded_numbers() {
        with_vm(|vm| {
            let descriptor = alloc(
                vm,
                "Ljava/lang/Object;",
                Native::SerialDescriptor {
                    name: "Record".into(),
                    elements: vec!["large".into(), "padded".into()],
                    element_annotations: vec![vec![], vec![]],
                },
            )
            .unwrap();
            let tree = alloc_json_node(
                vm,
                JsonVal::Object(vec![
                    ("large".into(), i64::MAX.encode()),
                    ("padded".into(), JsonVal::Str(" 42 ".into())),
                ]),
            )
            .unwrap();
            let decoder = json_decoder(vm, tree, None).unwrap();
            let args = [decoder, descriptor];
            assert_eq!(dec_decode_element_index(vm, &args).unwrap(), JValue::Int(0));
            assert_eq!(
                decode_integral_member::<i64>(vm, &[decoder, descriptor, JValue::Int(0)]).unwrap(),
                JValue::Long(i64::MAX)
            );
            assert_eq!(dec_decode_element_index(vm, &args).unwrap(), JValue::Int(1));
            assert_eq!(
                dec_decode_int_element(vm, &[decoder, descriptor, JValue::Int(1)]).unwrap(),
                JValue::Int(0)
            );
            assert_eq!(
                dec_decode_element_index(vm, &args).unwrap(),
                JValue::Int(-1)
            );
        });
    }

    #[test]
    fn sdk_singletons_preserve_false_and_json_trees() {
        let vm = &mut Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let tree = alloc_json_node(vm, JsonVal::Bool(false)).unwrap();
        let boolean = crate::vm::native::test_support::singleton(
            vm,
            "Lkotlinx/serialization/internal/BooleanSerializer;",
            "INSTANCE",
        );
        let value = run_serializer(vm, boolean, tree, None).unwrap();
        assert!(matches!(payload(vm, value), Some(Native::BoolBox(false))));
        assert!(matches!(
            run_serializer_encode(vm, boolean, value).unwrap(),
            JsonVal::Bool(false)
        ));
        let element = lazy_json_element_serializer(vm);
        assert_eq!(run_serializer(vm, element, tree, None).unwrap(), tree);
        let invalid = alloc_json_node(vm, JsonVal::Int(42)).unwrap();
        assert!(run_serializer(vm, boolean, invalid, None).is_err());
    }

    #[test]
    fn json_options_are_opt_in_and_structure_is_bounded() {
        assert!(parse_json(r#"{key: value}"#).is_err());
        assert!(parse_json_options(r#"{key: value}"#, true, false).is_ok());
        assert!(parse_json_options(r#"{key: value,}"#, true, false).is_err());
        assert!(parse_json_options(r#"{key: value,}"#, true, true).is_ok());
        assert!(parse_json_options("[1,2,]", false, true).is_ok());
        assert!(parse_json_options("[,1]", true, true).is_err());
        assert!(parse_json_options("[1,,]", true, true).is_err());
        assert!(parse_json_options("[true,false,null,12,1.5,word]", true, false).is_ok());
        let nested = "[".repeat(129) + "0" + &"]".repeat(129);
        assert!(parse_json(&nested).is_err());
    }

    fn configure_json(vm: &mut Vm, args: &[JValue]) -> R {
        json_builder_lenient(vm, &[args[1], JValue::Int(1)])?;
        json_builder_trailing(vm, &[args[1], JValue::Int(1)])?;
        Ok(JValue::Null)
    }

    #[test]
    fn json_builder_preserves_base_and_invalid_input_throws_catchable_exception() {
        let data = crate::test_fixture();
        let mut ctx = Context::new(&data).unwrap();
        let vm = ctx.vm();
        vm.register_native(ne!(
            "Ltest/JsonOptions;",
            "invoke",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            true,
            configure_json
        ))
        .unwrap();
        let callback = opaque_object(vm, "Ltest/JsonOptions;").unwrap();
        let base = opaque_object(vm, "Lkotlinx/serialization/json/Json;").unwrap();
        let customized =
            json_builder_default(vm, &[base, callback, JValue::Int(0), JValue::Null]).unwrap();
        assert_ne!(base, customized);
        let input = new_str(vm, "{key: value,}");
        let exception = json_parse_to_element(vm, &[base, input]).unwrap_err();
        assert!(
            matches!(exception, NatErr::Throw(id) if vm.class_desc_str(vm.arena.objects[id as usize].class) == "kotlinx.serialization.json.internal.JsonDecodingException")
        );
        assert!(json_parse_to_element(vm, &[customized, input]).is_ok());
        let copied = json_builder_default(
            vm,
            &[customized, JValue::Null, JValue::Int(2), JValue::Null],
        )
        .unwrap();
        assert!(json_parse_to_element(vm, &[copied, input]).is_ok());
        assert!(json_parse_to_element(vm, &[base, input]).is_err());
    }

    #[test]
    fn json_tree_accessors_parse_and_navigate() {
        let data = crate::test_fixture();
        let mut ctx = Context::new(&data).unwrap();
        let vm = ctx.vm();
        let json = opaque_object(vm, "Lkotlinx/serialization/json/Json;").unwrap();
        let text = new_str(vm, r#"{"name":"Dex","items":[1,2]}"#);
        let root = json_parse_to_element(vm, &[json, text]).unwrap();
        assert_eq!(json_element_get_object(vm, &[root]).unwrap(), root);

        let key = new_str(vm, "name");
        let name = json_object_get(vm, &[root, key]).unwrap();
        let content = json_primitive_content(vm, &[name]).unwrap();
        assert_eq!(jstr(vm, content).unwrap(), "Dex");

        let key = new_str(vm, "items");
        let items = json_object_get(vm, &[root, key]).unwrap();
        assert_eq!(json_element_get_array(vm, &[items]).unwrap(), items);
        assert_eq!(json_array_size(vm, &[items]).unwrap(), JValue::Int(2));
        let first = json_array_get(vm, &[items, JValue::Int(0)]).unwrap();
        let content = json_primitive_content(vm, &[first]).unwrap();
        assert_eq!(jstr(vm, content).unwrap(), "1");

        let iterator = json_array_iterator(vm, &[items]).unwrap();
        assert_eq!(iter_has_next(vm, &[iterator]).unwrap(), JValue::Int(1));
    }
}
