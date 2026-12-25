// 数据库查询结果行的类型定义 — 替代 as any

/** jacg_spring_controller 表行 */
export interface ControllerRow {
  record_id: number;
  method_hash: string;
  seq: number;
  show_uri: string;
  class_path: string | null;
  method_path: string | null;
  annotation_name: string;
  simple_class_name: string;
  full_method: string;
  return_type: string | null;
}

/** jacg_method_info 表行 */
export interface MethodInfoRow {
  record_id: number;
  method_hash: string;
  simple_class_name: string;
  method_name: string;
  class_name: string;
  full_method: string;
  return_type: string | null;
}

/** jacg_method_call 表行 */
export interface MethodCallRow {
  call_id: number;
  call_type: string;
  caller_method_hash: string;
  caller_simple_class_name: string;
  caller_method_name: string;
  caller_full_method: string;
  caller_line_number: number;
  callee_method_hash: string;
  callee_simple_class_name: string;
  callee_method_name: string;
  callee_full_method: string;
  callee_obj_type: string | null;
}

/** jacg_method_line_number 表行 */
export interface MethodLineNumberRow {
  method_hash: string;
  simple_class_name: string;
  method_name: string;
  min_line_number: number;
  max_line_number: number;
  full_method: string;
}

/** jacg_extends_impl 表行 */
export interface ExtendsImplRow {
  type: string;
  simple_class_name: string;
  class_name: string;
  upward_simple_class_name: string;
  upward_class_name: string;
}

/** jacg_method_annotation 表行 */
export interface MethodAnnotationRow {
  method_hash: string;
  annotation_name: string;
  attribute_name: string;
  attribute_value: string;
  full_method: string;
  return_type: string | null;
  simple_class_name: string;
}

/** jacg_mybatis_ms_table 表行 */
export interface MybatisMsTableRow {
  mapper_simple_class_name: string;
  mapper_method_name: string;
  sql_statement: string;
  table_name: string;
}

/** semantics.db - method_info 表行 */
export interface SemanticsMethodInfoRow {
  method_hash: string;
  tag: string;
  description: string;
  func_desc: string | null;
}

/** semantics.db - api_info 表行 */
export interface SemanticsApiInfoRow {
  method_hash: string;
  action: string | null;
  description: string | null;
}

/** semantics.db - table_info 聚合行 */
export interface TableCountRow {
  project: string;
  count: number;
}

/** semantics.db - mybatis_table_map 表行 */
export interface MybatisTableMapRow {
  mapper_class: string;
  method_name: string;
  sql_type: string;
  table_name: string;
}

/** COUNT(*) 聚合结果 */
export interface CountRow {
  count: number;
}

/** 表操作热度行 */
export interface TableOpsRow {
  table_name: string;
  op_count: number;
}

/** 表所属项目行 */
export interface TableProjectRow {
  project: string;
}

/** caller_method_hash 行 */
export interface CallerHashRow {
  caller_method_hash: string;
}
