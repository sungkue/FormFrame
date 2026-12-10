//! Every job input states its shape: no schema value is left open unless its description says
//! free-form. The same rule runs on the merged schema of an extension registry.

use formframe::{
    J, R,
    discovery::schema_gaps,
    ext::{
        CustomOpHandler, CustomOpSpec, ExtensionRegistry, PhysicsStepHook, job_schema,
        with_test_registry,
    },
    json::parse,
};

fn inputs(k: &str) -> bool {
    k.starts_with("op_")
}

fn pointers(gaps: Vec<String>) -> Vec<String> {
    gaps.into_iter()
        .map(|g| g.split(':').next().unwrap().to_owned())
        .collect()
}

#[test]
fn every_job_input_states_its_shape() {
    let gaps = schema_gaps(formframe::discovery::schema(), inputs);
    assert!(
        gaps.is_empty(),
        "job.schema.json inputs leave these values open:\n{}",
        gaps.join("\n")
    );
}

#[test]
fn gap_rule_names_each_open_node_and_spares_free_form() {
    let s = parse(
        br##"{"$defs":{
        "op_x":{"type":"object","properties":{
            "any":{},"said":{"description":"a value"},"free":{"description":"Free-form: user data"},
            "list":{"type":"array"},"bag":{"type":"object"},
            "map":{"type":"object","additionalProperties":{"type":"number"}},
            "pick":{"oneOf":[{"type":"string"},{"type":"object"}]},
            "shape":{"anyOf":[{"required":["a"]}]},
            "shared":{"$ref":"#/$defs/used"},
            "lost":{"$ref":"#/$defs/gone","description":"free-form: a merge left its def behind"}}},
        "used":{"type":"array"},
        "unused":{},
        "result_x":{"type":"object"}}}"##,
    )
    .unwrap();
    assert_eq!(
        pointers(schema_gaps(&s, inputs)),
        [
            "#/$defs/op_x/properties/any",
            "#/$defs/op_x/properties/bag",
            "#/$defs/op_x/properties/list",
            "#/$defs/op_x/properties/lost",
            "#/$defs/op_x/properties/pick/oneOf/1",
            "#/$defs/op_x/properties/said",
            "#/$defs/used",
        ]
    );
    // every def: the result and the unreferenced def as well
    assert_eq!(schema_gaps(&s, |_| true).len(), 9);
}

/// An extension op with its own `$defs` and one open array, the shape QA met in `cosmos.anchors`.
struct Orbit;
impl CustomOpHandler for Orbit {
    fn spec(&self) -> CustomOpSpec {
        CustomOpSpec {
            op: "mock-orbit",
            domain: "lookdev",
            summary: "Mock extension op.",
            schema: parse(
                br##"{"type":"object","required":["op"],"properties":{
                    "op":{"const":"mock-orbit"},
                    "pos":{"$ref":"#/$defs/vec3"},
                    "anchors":{"type":"array"}},
                    "$defs":{"vec3":{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3}}}"##,
            )
            .unwrap(),
            result_schema: None,
            uses_render_slot: false,
            batch_product: None,
        }
    }
    fn execute(&self, _job: &J) -> R<J> {
        Ok(J::Null)
    }
}

/// A shot field with no op behind it: free-form by rule.
struct Tide;
impl PhysicsStepHook for Tide {
    fn name(&self) -> &str {
        "mock_tide"
    }
    fn shot_field(&self) -> Option<&str> {
        Some("mock_tide")
    }
}

#[test]
fn the_rule_reads_the_merged_extension_schema() {
    let mut reg = ExtensionRegistry::new();
    reg.register_op(Orbit).register_physics(Tide);
    with_test_registry(reg, || {
        let merged = job_schema();
        assert_eq!(
            pointers(schema_gaps(&merged, inputs)),
            ["#/$defs/op_mock-orbit/properties/anchors"]
        );
        // the op's own def is hoisted under its op name and still resolves
        assert_eq!(
            merged["$defs"]["op_mock-orbit"]["properties"]["pos"]["$ref"],
            J::Str("#/$defs/mock-orbit.vec3".into())
        );
        assert!(merged["$defs"]["mock-orbit.vec3"]["items"].obj().is_ok());
    });
}
