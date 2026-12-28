use crate::infrastructure::db::{self, Conn, ValueRow};
use diesel::{OptionalExtension, sql_query};
use diesel_async::{AsyncConnection, RunQueryDsl};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Update {
    revision: i64,
    settings: Value,
}

pub(crate) enum Failure {
    Conflict,
    Invalid,
    Database,
}

pub(crate) async fn load(c: &mut Conn, change: Option<Update>) -> Result<Value, Failure> {
    if let Some(change) = &change
        && (change.revision < 0
            || !change.settings.is_object()
            || change.settings.to_string().len() > 1 << 20
            || change.settings.to_string().contains("\\u0000"))
    {
        return Err(Failure::Invalid);
    }
    c.transaction::<_,diesel::result::Error,_>(async |c|{
        let mut row=if let Some(mut change)=change{
            let mut values=vec![json!(change.revision)];
            for (key,_) in SETTINGS{
                let value=&mut change.settings.as_object_mut().unwrap();
                values.push(if value.get(*key).is_some_and(|v|theme_field(key,v)){value.remove(*key).unwrap()}else{Value::Null});
            }
            let row=db::batch("UPDATE mymedia.appearance SET revision=revision+1,configured=true,
            pref_theme=$2::text,
            pref_columns=$3::integer,
            pref_appearance=$4::text,
            pref_tint=$5::numeric[],
            pref_poster_tint=$6::boolean,
            pref_wallpaper=$7::text,
            pref_blur=$8::numeric,
            pref_font=$9::text,
            pref_size=$10::integer,
            pref_radius=$11::integer,
            pref_spacing=$12::integer,
            pref_poster_width=$13::integer,
            pref_layout=$14::text,
            pref_sidebar=$15::text[],
            pref_hidden=$16::text[],
            pref_motion=$17::boolean
            WHERE singleton AND revision=$1::bigint RETURNING revision,configured,pref_theme, pref_columns, pref_appearance, pref_tint, pref_poster_tint, pref_wallpaper, pref_blur, pref_font, pref_size, pref_radius, pref_spacing, pref_poster_width, pref_layout, pref_sidebar, pref_hidden, pref_motion",&values,&[],&[])?.get_result::<ValueRow>(c).await.optional()?;
            let Some(row)=row else{return Ok(None)};
            sql_query("DELETE FROM mymedia.appearance_property WHERE singleton").execute(c).await?;
            let mut extra=vec![];
            db::properties(&mut extra,&[json!(true)],&change.settings);
            db::insert(c,"INSERT INTO mymedia.appearance_property(singleton,ordinal,path,kind,string_value,number_value,boolean_value)",&["boolean","integer","text[]","text","text","numeric","boolean"],&extra).await?;
            row
        }else{
            sql_query("SELECT revision,configured,pref_theme, pref_columns, pref_appearance, pref_tint, pref_poster_tint, pref_wallpaper, pref_blur, pref_font, pref_size, pref_radius, pref_spacing, pref_poster_width, pref_layout, pref_sidebar, pref_hidden, pref_motion FROM mymedia.appearance WHERE singleton FOR SHARE").get_result::<ValueRow>(c).await?
        };
        let mut settings=if row.data["configured"]==true{json!({})}else{Value::Null};
        for &(key,col) in SETTINGS{if !row.data[col].is_null(){settings[key]=row.data[col].take();}}
        let extra=sql_query("SELECT * FROM mymedia.appearance_property WHERE singleton ORDER BY ordinal").load::<ValueRow>(c).await?;
        db::restore(&mut settings,ValueRow::list(extra)).map_err(diesel::result::Error::DeserializationError)?;
        Ok(Some(json!({"revision":row.data["revision"],"settings":settings})))
    }).await.map_err(|_|Failure::Database)?.ok_or(Failure::Conflict)
}
const SETTINGS: &[(&str, &str)] = &[
    ("theme", "pref_theme"),
    ("columns", "pref_columns"),
    ("appearance", "pref_appearance"),
    ("tint", "pref_tint"),
    ("posterTint", "pref_poster_tint"),
    ("wallpaper", "pref_wallpaper"),
    ("blur", "pref_blur"),
    ("font", "pref_font"),
    ("size", "pref_size"),
    ("radius", "pref_radius"),
    ("spacing", "pref_spacing"),
    ("posterWidth", "pref_poster_width"),
    ("layout", "pref_layout"),
    ("sidebar", "pref_sidebar"),
    ("hidden", "pref_hidden"),
    ("motion", "pref_motion"),
];
fn theme_field(key: &str, v: &Value) -> bool {
    match key {
        "columns" | "size" | "radius" | "spacing" | "posterWidth" => {
            v.as_i64().is_some_and(|n| i32::try_from(n).is_ok())
        }
        "motion" | "posterTint" => v.is_boolean(),
        "blur" => v.is_number(),
        "tint" => v.as_array().is_some_and(|a| a.iter().all(Value::is_number)),
        "sidebar" | "hidden" => v.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
        _ => v.is_string(),
    }
}
