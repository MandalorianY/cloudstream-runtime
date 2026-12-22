//! java.io.File host shims.

use crate::vm::native::*;

/// Implementation delegates to the Android sandbox shims.
#[cfg(feature = "android")]
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/io/File;"]
        instance "<init>" "(Ljava/lang/String;)V" => crate::vm::native::android::file_init_string;
        instance "<init>" "(Ljava/io/File;Ljava/lang/String;)V" => crate::vm::native::android::file_init_parent_string;
        instance "<init>" "(Ljava/lang/String;Ljava/lang/String;)V" => crate::vm::native::android::file_init_parent_strings;
        instance "mkdirs" "()Z" => crate::vm::native::android::file_mkdirs;
        instance "exists" "()Z" => crate::vm::native::android::file_exists;
        instance "setLastModified" "(J)Z" => crate::vm::native::android::file_set_last_modified;
        instance "lastModified" "()J" => crate::vm::native::android::file_last_modified;
        instance "length" "()J" => crate::vm::native::android::file_length;
        instance "isDirectory" "()Z" => crate::vm::native::android::file_is_directory;
        instance "isFile" "()Z" => crate::vm::native::android::file_is_file;
        instance "createNewFile" "()Z" => crate::vm::native::android::file_create_new_file;
        instance "delete" "()Z" => crate::vm::native::android::file_delete;
        instance "getAbsolutePath" "()Ljava/lang/String;" => crate::vm::native::android::file_get_absolute_path;
        instance "getCanonicalPath" "()Ljava/lang/String;" => crate::vm::native::android::file_get_canonical_path;
        instance "getPath" "()Ljava/lang/String;" => crate::vm::native::android::file_get_path;
        instance "getName" "()Ljava/lang/String;" => crate::vm::native::android::file_get_name;
        instance "getParent" "()Ljava/lang/String;" => crate::vm::native::android::file_get_parent;
        instance "getParentFile" "()Ljava/io/File;" => crate::vm::native::android::file_get_parent_file;
        static "createTempFile" "(Ljava/lang/String;Ljava/lang/String;Ljava/io/File;)Ljava/io/File;" => crate::vm::native::android::file_create_temp_file;
        static "createTempFile" "(Ljava/lang/String;Ljava/lang/String;)Ljava/io/File;" => crate::vm::native::android::file_create_temp_file_default_dir;
        instance "renameTo" "(Ljava/io/File;)Z" => crate::vm::native::android::file_rename_to;
    ["Lkotlin/io/FilesKt;"] static "resolve" "(Ljava/io/File;Ljava/lang/String;)Ljava/io/File;" => crate::vm::native::android::fileskt_resolve;
    ["Ljava/io/File;"]
        instance "listFiles" "(Ljava/io/FileFilter;)[Ljava/io/File;" => crate::vm::native::android::file_list_files;
        instance "listFiles" "()[Ljava/io/File;" => crate::vm::native::android::file_list_files;
    ["Ljava/io/FileOutputStream;"]
        instance "<init>" "(Ljava/io/File;)V" => crate::vm::native::android::file_output_stream_init;
        instance "write" "([B)V" => crate::vm::native::output_stream_write_bytes;
        instance "write" "([BII)V" => crate::vm::native::output_stream_write_range;
        instance "write" "(I)V" => crate::vm::native::output_stream_write_byte;
        instance "flush" "()V" => crate::vm::native::android::file_output_stream_flush;
        instance "close" "()V" => crate::vm::native::android::file_output_stream_close;
};
