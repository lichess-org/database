use std::sync::Arc;

use arrow::datatypes::{DataType, Field, Schema, SchemaRef};
use parquet::{
    basic::{Compression, Encoding, ZstdLevel},
    file::properties::{EnabledStatistics, WriterProperties, WriterPropertiesBuilder},
    schema::types::ColumnPath,
};

pub struct Column {
    field: Field,
    compression: Compression,
    dictionary: bool,
    dictionary_page_size_limit: Option<usize>,
    encoding: Option<Encoding>,
}

impl Column {
    pub fn new(name: &str, data_type: DataType, nullable: bool) -> Column {
        Column {
            field: Field::new(name, data_type, nullable),
            compression: zstd(3),
            dictionary: false,
            dictionary_page_size_limit: None,
            encoding: None,
        }
    }

    pub fn zstd(self, level: i32) -> Column {
        Column {
            compression: zstd(level),
            ..self
        }
    }

    pub fn uncompressed(self) -> Column {
        Column {
            compression: Compression::UNCOMPRESSED,
            ..self
        }
    }

    pub fn dictionary(self) -> Column {
        Column {
            dictionary: true,
            ..self
        }
    }

    pub fn dictionary_page_size_limit(self, limit: usize) -> Column {
        Column {
            dictionary_page_size_limit: Some(limit),
            ..self
        }
    }

    pub fn encoding(self, encoding: Encoding) -> Column {
        Column {
            encoding: Some(encoding),
            ..self
        }
    }

    fn path(&self) -> ColumnPath {
        ColumnPath::new(match self.field.data_type() {
            DataType::List(_) => vec![
                self.field.name().clone(),
                "list".to_owned(),
                Field::LIST_FIELD_DEFAULT_NAME.to_owned(),
            ],
            _ => vec![self.field.name().clone()],
        })
    }
}

pub fn list(item: DataType, nullable: bool) -> DataType {
    DataType::List(Arc::new(Field::new_list_field(item, nullable)))
}

pub fn schema(columns: &[Column]) -> SchemaRef {
    Arc::new(Schema::new(
        columns
            .iter()
            .map(|column| column.field.clone())
            .collect::<Vec<_>>(),
    ))
}

pub fn writer_properties(columns: &[Column], builder: WriterPropertiesBuilder) -> WriterProperties {
    let mut builder = builder
        .set_statistics_enabled(EnabledStatistics::Page)
        .set_compression(zstd(3))
        .set_dictionary_enabled(false);
    for column in columns {
        let path = column.path();
        builder = builder
            .set_column_compression(path.clone(), column.compression)
            .set_column_dictionary_enabled(path.clone(), column.dictionary);
        if let Some(limit) = column.dictionary_page_size_limit {
            builder = builder.set_column_dictionary_page_size_limit(path.clone(), limit);
        }
        if let Some(encoding) = column.encoding {
            builder = builder.set_column_encoding(path, encoding);
        }
    }
    builder.build()
}

fn zstd(level: i32) -> Compression {
    Compression::ZSTD(ZstdLevel::try_new(level).expect("valid zstd level"))
}

#[cfg(test)]
pub mod tests {
    use arrow::{array::RecordBatch, compute::cast, util::display::array_value_to_string};
    use bytes::Bytes;
    use parquet::arrow::{
        ArrowSchemaConverter, ArrowWriter, arrow_reader::ParquetRecordBatchReaderBuilder,
    };

    use super::*;

    pub fn assert_leaf_paths(columns: &[Column]) {
        let descriptor = ArrowSchemaConverter::new()
            .convert(&schema(columns))
            .unwrap();
        assert_eq!(
            columns.iter().map(Column::path).collect::<Vec<_>>(),
            descriptor
                .columns()
                .iter()
                .map(|leaf| leaf.path().clone())
                .collect::<Vec<_>>()
        );
    }

    pub fn roundtrip(
        batch: &RecordBatch,
        properties: WriterProperties,
    ) -> Vec<Vec<(String, String)>> {
        let mut buffer = Vec::new();
        let mut writer =
            ArrowWriter::try_new(&mut buffer, batch.schema(), Some(properties)).unwrap();
        writer.write(batch).unwrap();
        writer.close().unwrap();

        let reader = ParquetRecordBatchReaderBuilder::try_new(Bytes::from(buffer))
            .unwrap()
            .build()
            .unwrap();
        let mut rows = Vec::new();
        for read in reader {
            let read = read.unwrap();
            assert_eq!(read.schema(), batch.schema());
            for row in 0..read.num_rows() {
                rows.push(
                    read.schema()
                        .fields()
                        .iter()
                        .zip(read.columns())
                        .map(|(field, column)| {
                            let column = match field.data_type() {
                                DataType::Timestamp(unit, Some(_)) => {
                                    cast(column, &DataType::Timestamp(*unit, None)).unwrap()
                                }
                                _ => Arc::clone(column),
                            };
                            (
                                field.name().clone(),
                                array_value_to_string(&column, row).unwrap(),
                            )
                        })
                        .collect(),
                );
            }
        }
        rows
    }
}
