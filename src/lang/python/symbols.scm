(function_definition name: (identifier) @name) @definition.function

(class_definition name: (identifier) @name) @definition.class

(module
  (expression_statement
    (assignment left: (identifier) @name)) @definition.variable)

; Class-level attributes (dataclass/pydantic fields, settings, constants).
(class_definition
  body: (block
    (expression_statement
      (assignment left: (identifier) @name)) @definition.variable))
