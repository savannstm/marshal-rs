# Prints one "ID<TAB>result" line per probe: L = what a load does, D = what a dump writes, S = expected to be the same
# everywhere, X = further load cases. Ruby 1.8.1 syntax; 1.8 needs `-Ku` for the non-ASCII constant names, and TZ=UTC0
# keeps the Time probes comparable. `run.rb` runs it that way.
$stdout.sync = true
$stderr.reopen($stdout)

def bin(s)
  s = s.dup
  s.force_encoding("ASCII-8BIT") if s.respond_to?(:force_encoding)
  s
end

def utf8(s)
  s = s.dup
  s.force_encoding("UTF-8") if s.respond_to?(:force_encoding)
  s
end

# Bytes as one printable line, the same on every version.
def esc(s)
  s.unpack("C*").map { |b| b >= 32 && b < 127 && b != 92 ? b.chr : "\\x%02x" % b }.join
end

def clean(text)
  esc(bin(text.to_s).gsub(/\s+/, " ").gsub(/0x[0-9a-f]+/, "0x?"))[0, 110]
end

def probe(id)
  puts "#{id}\t#{yield}"
rescue Exception => e
  puts "#{id}\t!#{e.class}: #{clean(e.message)}"
end

def load_b(s)
  Marshal.load(bin("\004\010" + bin(s)))
end

def dumped(v)
  esc(Marshal.dump(v)[2..-1])
end

def num(v)
  case v
  when Float then v.nan? ? "nan" : "%.17g" % v
  when Integer then v.to_s
  else clean(v.inspect)
  end
end

NON_ASCII = utf8("R\303\251")
NA_MOD = utf8("M\303\251")
begin
  Object.const_set(NON_ASCII, Class.new)
  Object.const_set(NA_MOD, Module.new)
rescue NameError => e
  puts "NOTE.const_set	!#{e.class}"
end
class Plain; end
class Str2 < String; end
class Um
  def marshal_dump; 1; end
  def marshal_load(v); end
end
class Ud
  def initialize(s = "x"); @s = s; end
  def _dump(l); @s; end
  def self._load(s); new(s); end
end
module Ext; end
St = Struct.new(:a, :b)

# ---- load -------------------------------------------------------------------
[["x", "x"], ["nul", "\000"], ["space", " "], ["zero", "0"], ["minus", "-"], ["plus", "+"]].each do |name, sign|
  probe("L01.sign_#{name}") { num(load_b("l" + sign + "\006\001\000")) }
end
probe("L02.len0_plus") { num(load_b("l+\000")) }
probe("L02.len0_minus") { num(load_b("l-\000")) }
probe("L03.neglen_1") { num(load_b("l+\372")) }
probe("L03.neglen_5") { num(load_b("l+\366")) }
probe("L04.leading_zeros") { v = load_b("l+\007\001\000\000\000"); "#{v} redump=#{dumped(v)}" }
probe("L05.neg_array") { load_b("[\372").inspect }
probe("L05.neg_hash") { load_b("{\372").inspect }
probe("L05.neg_hashdef") { clean(load_b("}\3720").inspect) }
probe("L05.neg_string") { load_b("\"\372").inspect }
probe("L05.neg_ivarcount") { clean(load_b("I\"\006a\372").inspect) }

["NaN", "Infinity", "-Infinity", "+inf", "INF", "-nan", "nan", "inf", "-inf", "0x10", "1_000", " 1.5", "1.5abc", "abc", "", "1e5", "1.", ".5"].each do |t|
  probe("L07.float[#{t}]") { num(load_b("f" + (t.length + 5).chr + t)) rescue raise }
end
probe("L07.float[empty]") { num(load_b("f\000")) }

[["ff_fe", "1.5\000\377\376"], ["00_01", "1.5\000\000\001"], ["99_9a", "1.5\000\231\232"], ["empty", "1.5\000"],
 ["old_0.1", "0.10000000000000001\000\231\232"], ["short_text_tail", "0.1\000\231\232"],
 ["1.2_tail", "1.2\00033"], ["inf_tail", "inf\000\377\376"]].each do |name, t|
  probe("L08.tail_#{name}") { num(load_b("f" + (t.length + 5).chr + t)) }
end

[["ff", "\377"], ["10", "\020"], ["20", "\040"], ["40", "\100"], ["80", "\200"], ["08", "\010"]].each do |name, o|
  probe("L09.regopt_#{name}") { r = load_b("/\006a" + o); "#{r.inspect} options=#{r.options}" }
end

[[4, 0], [4, 7], [4, 9], [3, 8], [5, 8]].each do |maj, min|
  probe("L10.version_#{maj}_#{min}") { num(Marshal.load(bin(maj.chr + min.chr + "0"))) }
end
probe("L11.trailing") { num(load_b("i\006garbage")) }

[["2^30", "\004\000\000\000\100"], ["2^31-1", "\004\377\377\377\177"], ["0x80000000", "\004\000\000\000\200"],
 ["0xffffffff", "\004\377\377\377\377"], ["neg_-2^30-1", "\374\377\377\377\277"], ["neg_0", "\374\000\000\000\000"],
 ["neg_-2^31-1", "\374\377\377\377\177"]].each do |name, b|
  probe("L13.int5_#{name}") { v = load_b("i" + b); "#{v} redump=#{dumped(v)}" }
end

%w[1e300 1e+300 1e100 1e-300 5e-324 2.2250738585072014e-308 1.7976931348623157e308 1e308 1.0000000000000001e+300].each do |t|
  probe("L14.extreme[#{t}]") { num(load_b("f" + (t.length + 5).chr + t)) }
end

# ---- load: further cases ---------------------------------------------------
[["nil", "I0"], ["true", "IT"], ["fixnum", "Ii\006"]].each do |name, head|
  probe("X01.ivar_on_#{name}") { num(load_b(head + "\006:\007@ai\006")) }
end
probe("X01.ivar_on_symbol") { num(load_b("I:\006q\006:\007@ai\006")) }
probe("X01.ivar_on_float") { num(load_b("If\0061\006:\007@ai\006")) }
probe("X01.ivar_on_bignum") { num(load_b("Il+\012\000\000\000\000\000\000\000\000\001\000\006:\007@ai\006")) }
probe("X02.extend_float") { num(load_b("e:\010Extf\0061")) }
probe("X02.extend_nil") { num(load_b("e:\010Ext0")) }
probe("X02.extend_fixnum") { num(load_b("e:\010Exti\006")) }
probe("X03.class_ref_bare") { load_b("c\010R\303\251"); "ok" }
probe("X03.class_ref_Etrue") { load_b("Ic\010R\303\251\006:\006ET"); "ok" }
probe("X03.module_ref_bare") { load_b("m\010M\303\251"); "ok" }
probe("X03.module_ref_Etrue") { load_b("Im\010M\303\251\006:\006ET"); "ok" }
probe("X03.ascii_class_ref_Etrue") { load_b("Ic\012Plain\006:\006ET"); "ok" }
probe("X04.obj_classname_bare") { load_b("o:\010R\303\251\000"); "ok" }
probe("X04.obj_classname_tagged") { load_b("oI:\010R\303\251\006:\006ET\000"); "ok" }
probe("X04.ivarname_bare") { load_b("o:\012Plain\006:\010@\303\251i\006"); "ok" }
probe("X04.ivarname_tagged") { load_b("o:\012Plain\006I:\010@\303\251\006:\006ETi\006"); "ok" }
probe("X05.sym_value_bare") { load_b(":\007\303\251"); "ok" }
probe("X05.sym_value_Etrue") { load_b("I:\007\303\251\006:\006ET"); "ok" }
probe("X05.sym_binary_bare") { load_b(":\007\377\376"); "ok" }
probe("X05.sym_binary_emptyI") { load_b("I:\007\377\376\000"); "ok" }
probe("X06.identity_hash") do
  h = load_b("C:\011Hash{\000")
  "#{h.class} identity=#{h.respond_to?(:compare_by_identity?) ? h.compare_by_identity? : 'no such method'}"
end
probe("X07.string_unknown_encoding") do
  s = load_b("I\"\006a\006:\015encoding\"\011Nope")
  "#{s.respond_to?(:encoding) ? s.encoding.name : '-'} ivars=#{s.instance_variables.inspect}"
end
probe("X07.string_Etrue") do
  s = load_b("I\"\006a\006:\006ET")
  "#{s.respond_to?(:encoding) ? s.encoding.name : '-'} ivars=#{s.instance_variables.inspect} redump=#{dumped(s)}"
end

# ---- "same everywhere" -------------------------------------------------------
probe("S01.link_symbol") { dumped([:a, :a]) }
probe("S01.link_string") { s = "x"; dumped([s, s]).gsub(/\\x06:\\x06E[TF]/, "{E}") }
probe("S01.link_float_same_obj") { x = 0.5; dumped([x, x]) }
probe("S01.link_float_literals") { dumped([0.5, 0.5]) }
probe("S01.link_float_computed") { a = "0.5".to_f; b = "0.5".to_f; dumped([a, b]) }
probe("S01.link_float_1e300") { x = 1e300; dumped([x, x]).sub(/^(.{12}).*(.{8})$/, '\1...\2') }
probe("S01.link_bignum_same_obj") { b = 2**70; dumped([b, b]) }
probe("S01.link_bignum_2^40") { b = 2**40; dumped([b, b]) }
probe("S01.link_bignum_2^30") { b = 2**30; dumped([b, b]) }
probe("S01.link_fixnum") { dumped([1, 1]) }
probe("S01.link_array") { a = []; dumped([a, a]) }
probe("S01.link_after_bignum") { s = bin("x"); dumped([2**40, s, s]) }
probe("S02.bignum_pos") { dumped(2**70) }
probe("S02.bignum_neg") { dumped(-(2**70)) }
probe("S03.U") { dumped(Um.new) }
probe("S03.u") { dumped(Ud.new(bin("x"))) }
probe("S03.e") { dumped(Object.new.extend(Ext)) }
probe("S03.C") { dumped(Str2.new(bin("x"))) }
probe("S05.c_names_module") { load_b("c\017Comparable").inspect }
probe("S05.m_names_class") { load_b("m\013String").inspect }
probe("S05.M_names_class") { load_b("M\013String").inspect }
probe("S05.undefined_class") { load_b("c\010Zzz").inspect }
probe("S05.undefined_obj") { load_b("o:\010Zzz\000").inspect }
probe("S06.bad_link") { load_b("@\006").inspect }
probe("S06.bad_symlink") { load_b(";\006").inspect }
probe("S07.empty_input") { Marshal.load("").inspect }
probe("S07.header_only") { load_b("").inspect }
probe("S07.truncated_bignum") { load_b("l+\007\001").inspect }
probe("S07.string_count_big") { load_b("\"\012ab").inspect }
probe("S07.ivar_count_big") { load_b("I\"\000\012").inspect }
probe("S07.array_count_big") { load_b("[\0120").inspect }

# ---- dump ----------------------------------------------------------------------
[["2^30-1", 2**30 - 1], ["2^30", 2**30], ["-2^30", -(2**30)], ["-2^30-1", -(2**30) - 1], ["2^62", 2**62]].each do |n, v|
  probe("D32.int_#{n}") { dumped(v) }
end
inf = 1.0 / 0.0
[["0.1", 0.1], ["third", 1.0 / 3], ["1.5", 1.5], ["100.0", 100.0], ["1e16", 1e16], ["1e17", 1e17], ["1.5e-9", 1.5e-9],
 ["0.0001", 0.0001], ["1e100", 1e100], ["123456789012345.0", 123456789012345.0], ["5e-324", "5e-324".to_f],
 ["max", [0x7fefffffffffffff].pack("Q").unpack("d")[0]], ["nan", 0.0 / 0.0], ["inf", inf], ["-inf", -inf], ["-0.0", -0.0], ["0.0", 0.0]].each do |n, v|
  probe("D33.float_#{n}") { dumped(v) }
end
probe("D33.reload_5e-324") { v = "5e-324".to_f; Marshal.load(Marshal.dump(v)) == v }

probe("D37.str_default_literal") { dumped("ab") }
probe("D37.str_forced_utf8") { dumped(utf8("ab")) }
if "".respond_to?(:force_encoding)
  probe("D37.str_usascii") { dumped("ab".dup.force_encoding("US-ASCII")) }
  probe("D37.str_binary") { dumped("ab".dup.force_encoding("BINARY")) }
  probe("D37.str_sjis") { dumped("ab".dup.force_encoding("Shift_JIS")) }
  probe("D37.binary_name") { Encoding.find("BINARY").name }
end
probe("D38.sym_ascii") { dumped(:abc) }
probe("D38.sym_nonascii_utf8") { dumped(utf8("\303\251").to_sym) }
probe("D38.sym_binary") { dumped(bin("\377\376").to_sym) }
if "".respond_to?(:force_encoding)
  probe("D38.sym_sjis") { dumped("\203A".dup.force_encoding("Shift_JIS").to_sym) }
end
probe("D39.regexp") { dumped(/ab/) }
probe("D39.regexp_mix") { dumped(/ab/mix) }
probe("D39.regexp_n") { dumped(/ab/n) }
probe("D39.regexp_utf8") { dumped(Regexp.new(utf8("\303\251"))) }
probe("D40.udump_utf8") { dumped(Ud.new(utf8("\303\251"))) }
probe("D40.udump_binary") { dumped(Ud.new(bin("\377"))) }
probe("D40.subclass") { dumped(Str2.new(utf8("x"))) }
probe("D41.string_ivars") do
  s = utf8("x").dup
  s.instance_variable_set("@z", 1)
  s.instance_variable_set("@a", 2)
  dumped(s)
end
probe("D42.shared_string") { s = utf8("x").dup; dumped([s, s]) }
probe("D43.time_epoch_utc") { dumped(Time.at(0).utc) }
probe("D43.time_utc_usec") { dumped(Time.utc(2000, 1, 2, 3, 4, 5, 678901)) }
probe("D43.time_local") { dumped(Time.local(2000, 1, 2, 3, 4, 5)) }
probe("D43.time_offset") { dumped(Time.new(2000, 1, 2, 3, 4, 5, "+09:00")) }
probe("D43.time_nsec") { dumped(Time.at(Rational(1, 3)).utc) }
probe("D44.range") { dumped(1..5) }
probe("D45.ivars_abcd") do
  o = Plain.new
  %w[@a @b @c @d].each { |n| o.instance_variable_set(n, 1) }
  dumped(o)
end
probe("D45.ivars_zyx_long") do
  o = Plain.new
  %w[@zeta @alpha @mid @id @name].each { |n| o.instance_variable_set(n, 1) }
  dumped(o)
end
probe("D46.exception") { dumped(RuntimeError.new(bin("m"))) }
probe("D46.exception_ivar") do
  e = RuntimeError.new(bin("m"))
  e.instance_variable_set("@x", 1)
  dumped(e)
end
probe("D46.exception_raised") do
  begin
    raise RuntimeError, bin("m")
  rescue => e
    # The names only: the backtrace itself holds this file's lines.
    Marshal.dump(e).scan(/:.(bt_locations|bt|mesg|cause)/n).join(",")
  end
end
probe("D46.exception_cause") do
  begin
    begin
      raise "a"
    rescue
      raise "b"
    end
  rescue => e
    Marshal.dump(e).include?("cause") ? "has cause ivar" : "no cause ivar"
  end
end
probe("D46.name_error") { dumped(NameError.new(bin("m"), :foo)) }
probe("D47.identity_hash") { h = {}; h.compare_by_identity; dumped(h) }
require "set"
probe("D48.set") { dumped(Set.new([1])) }
probe("D48.set_empty") { dumped(Set.new) }
probe("D49.struct") { dumped(St.new(1, 2)) }
probe("D49.struct_ivar") { s = St.new(1, 2); s.instance_variable_set("@x", 3); dumped(s) }
probe("D50.data") do
  next_ = defined?(Data) && Data.respond_to?(:define)
  next_ ? dumped(Object.const_set(:Dt, Data.define(:a)).new(1)) : "no Data.define"
end
probe("D50.anon_struct") { dumped(Struct.new(:a).new(1)) }
probe("D50.anon_class_instance") { dumped(Class.new.new) }
probe("D50.anon_class") { dumped(Class.new) }
probe("D50.anon_module_extend") { dumped(Object.new.extend(Module.new)) }
probe("D50.singleton") { o = Object.new; def o.x; end; dumped(o) }
probe("D51.rational_builtin?") { dumped(Rational(3, 4)) }
probe("D51.complex_builtin?") { dumped(Complex(1, 2)) }
probe("D52.proc") { dumped(proc { }) }
probe("D52.method") { dumped([].method(:size)) }
probe("D52.io") { dumped($stdin) }
probe("D52.default_proc") { dumped(Hash.new { }) }
probe("D53.class_ref") { dumped(Object.const_get(NON_ASCII)) }
probe("D53.module_ref") { dumped(Object.const_get(NA_MOD)) }
probe("D53.object") { dumped(Object.const_get(NON_ASCII).new) }
probe("D53.ivar_name") { o = Plain.new; o.instance_variable_set(utf8("@\303\251"), 1); dumped(o) }
probe("D53.own_reload_class") { Marshal.load(Marshal.dump(Object.const_get(NON_ASCII))); "ok" }
probe("D53.own_reload_object") { Marshal.load(Marshal.dump(Object.const_get(NON_ASCII).new)); "ok" }
probe("D53.own_reload_binsym") { Marshal.load(Marshal.dump(bin("\377\376").to_sym)); "ok" }
probe("D54.hash_order") do
  h = {}
  ["b", "a", "c"].each { |k| h[k] = 1 }
  h[:z] = 1
  h[10] = 1
  h[2] = 1
  dumped(h).gsub(/I?"\\x06(\w)(\\x06:\\x06E[TF]|\\x06;\\x00[TF])?/, '\1,')
end
probe("D55.ruby2_keywords_hash") do
  if respond_to?(:ruby2_keywords, true)
    def self.kw(*a); a; end
    (class << self; self; end).send(:ruby2_keywords, :kw)
    dumped(kw(:a => 1).last)
  else
    "no ruby2_keywords"
  end
end
probe("D56.encoding_object") { dumped(Encoding::UTF_8) }
probe("D57.object_class_instance_float_ivar") { f = 1.5; f.instance_variable_set("@a", 1); dumped(f) }

# ---- load: instance variables, `extend` and wrappers ----------------------------
class Rx < Regexp; end
class H2 < Hash; end
module Ext2; end
class Um2
  def marshal_dump; 1; end
  def marshal_load(v); $seen = kind_of?(Ext); end
end
class Dir
  def _load_data(v); @got = v; end
end

def ivs(o) o.instance_variables.map { |i| i.to_s }.sort.join(",") end
def shown(o) "#{o.class} #{clean(o.inspect)} ivars=[#{ivs(o)}]" end
def enc_of(o) o.respond_to?(:encoding) ? o.encoding.name : "-" end
# A chunk of fewer than 123 bytes: its packed length and itself.
def chunk(s) (s.length == 0 ? "\000" : (s.length + 5).chr) + s end
def probe_load(id, bytes) probe(id) { shown(load_b(bytes)) } end
def kw_flag(h) Hash.respond_to?(:ruby2_keywords_hash?) ? Hash.ruby2_keywords_hash?(h) : "n/a" end

probe("X01.zero_ivars_on_nil") { "ok #{load_b("I0\000").class}" }
probe("X02.extend_true") { "ok #{load_b("e:\010ExtT").class}" }
probe("X02.extend_false") { "ok #{load_b("e:\010ExtF").class}" }
probe("X02.extend_symbol") { "ok #{load_b("e:\010Ext:\006q").class}" }
probe("X02.extend_bignum") { "ok #{load_b("e:\010Extl+\012\000\000\000\000\000\000\000\000\001\000").class}" }

# 1.8 and 1.9 keep the ivar on the class itself, so these have their own class and module.
class Inked; end
module Ink; end
probe_load "X08.zero_ivars_on_class", "Ic\012Inked\000"
probe_load "X08.zero_ivars_on_old_module", "IM\010Ink\000"
probe_load "X08.E_on_old_module", "IM\010Ink\006:\006ET"
probe_load "X08.ivar_on_class", "Ic\012Inked\006:\007@ai\006"
probe_load "X08.ivar_on_module", "Im\010Ink\006:\007@ai\006"
probe_load "X08.ivar_on_old_module", "IM\010Ink\006:\007@ai\006"
probe_load "X08.E_then_ivar_on_class", "Ic\012Inked\007:\006ET:\007@ai\006"
probe_load "X08.ivar_then_E_on_class", "Ic\012Inked\007:\007@ai\006:\006ET"

probe_load "X09.E_on_array", "I[\000\006:\006ET"
probe_load "X09.E_on_hash", "I{\000\006:\006ET"
probe_load "X09.E_on_object", "o:\012Plain\006:\006ET"
probe_load "X09.E_on_struct", "IS:\007St\007:\006a0:\006b0\006:\006ET"
probe_load "X09.encoding_on_array", "I[\000\006:\015encoding\"\012UTF-8"

probe_load "X10.K_on_array", "I[\000\006:\006KT"
probe_load "X10.K_on_object", "o:\012Plain\006:\006KT"
[["true", "T"], ["false", "F"]].each do |name, c|
  probe("X10.K_#{name}_on_hash") { h = load_b("I{\000\006:\006K" + c); "flag=#{kw_flag(h)} ivars=[#{ivs(h)}]" }
end

[["E_int", ":\006Ei\006"], ["E_nil", ":\006E0"], ["name_lower", ":\015encoding\"\012utf-8"],
 ["name_binary", ":\015encoding\"\013BINARY"], ["name_int", ":\015encodingi\006"]].each do |name, tail|
  probe("X11.#{name}") { s = load_b("I\"\006a\006" + tail); "#{enc_of(s)} ivars=[#{ivs(s)}]" }
end
probe("X11.E_twice") { s = load_b("I\"\006a\007:\006ET;\000F"); "#{enc_of(s)} ivars=[#{ivs(s)}]" }

probe("X12.sym_broken_utf8") { "ok #{enc_of(load_b("I:\007\377\376\006:\006ET").to_s)}" }
probe("X12.sym_broken_usascii") { "ok #{enc_of(load_b("I:\007\377\376\006:\006EF").to_s)}" }

probe("X13.sym_empty") { "len=#{load_b(":\000").to_s.length}" }
probe("X13.sym_with_nul") { "len=#{load_b(":\010a\000b").to_s.length}" }
probe_load "X13.ivarname_without_at", "o:\012Plain\006:\006ai\006"
probe_load "X13.ivarname_empty", "o:\012Plain\006:\000i\006"

probe_load "X14.E_on_symlink", "[\007:\006qI;\000\006:\006ET"
probe_load "X14.ivar_on_symlink", "[\007:\006qI;\000\006:\007@ai\006"

probe_load "X15.double_I", "II\"\006a\006:\007@ai\006\006:\007@bi\007"
probe("X15.I_on_link") { v = load_b("[\007\"\006aI@\006\006:\007@ai\006"); "#{v[0].equal?(v[1])} [#{ivs(v[0])}]" }

probe_load "X16.struct_fewer", "S:\007St\006:\006ai\006"
probe_load "X16.struct_more", "S:\007St\010:\006ai\006:\006bi\007:\006ci\010"
probe_load "X16.struct_reordered", "S:\007St\007:\006bi\006:\006ai\007"

probe_load "X17.e_with_same_class", "e:\012Plaino:\012Plain\000"
probe("X17.e_module_then_class") { "ok ext=#{load_b("e:\010Exte:\012Plaino;\006\000").kind_of?(Ext)}" }
probe_load "X17.e_with_other_class", "e:\013Stringo:\012Plain\000"
probe_load "X17.e_class_on_string", "e:\013String\"\006a"

# `a\qb\\qc\yd`: one single and one double backslash.
ESCAPES = "a\\qb\\\\qc\\yd"
probe("X18.regexp_escapes_no_encoding") { clean(load_b("/" + chunk(ESCAPES) + "\000").source) }
probe("X18.regexp_escapes_with_E") { clean(load_b("I/" + chunk(ESCAPES) + "\000\006:\006EF").source) }
probe("X18.regexp_subclass_with_E") { clean(load_b("IC:\007Rx/" + chunk(ESCAPES) + "\000\006:\006EF").source) }

probe_load "X19.regexp_ivar", "I/\006a\000\007:\006EF:\007@ai\006"
probe_load "X19.regexp_subclass_ivar", "IC:\007Rx/\006a\000\007:\006EF:\007@ai\006"

probe("X20.userdef_ivar_target") do
  v = load_b("Iu:\007Ud\006x\006:\007@a\"\006y")
  "obj=[#{ivs(v)}] data=[#{ivs(v.instance_variable_get("@s"))}]"
end
probe("X20.userdef_link_order") do
  v = load_b("[\010Iu:\007Ud\006x\006:\007@a\"\006y@\006@\007")
  "@1=#{v[1].class} @2=#{v[2].class}"
end
probe_load "X21.userdef_links_itself", "Iu:\007Ud\006x\006:\007@a@\000"

probe("X22.usermarshal_extended") { $seen = nil; v = load_b("e:\010ExtU:\010Um2i\006"); "during_load=#{$seen} after=#{v.kind_of?(Ext)}" }
probe("X22.usermarshal_with_I") { "[#{ivs(load_b("IU:\010Um2i\006\006:\007@ai\006"))}]" }
probe("X22.usermarshal_data_ivars") { "[#{ivs(load_b("U:\010Um2I\"\006x\006:\007@ai\006"))}]" }

probe_load "X23.data_on_plain_class", "d:\012Plain0"
probe("X23.data_on_Dir") { v = load_b("d:\010Dir\"\006x"); "ok #{v.class} ivars=[#{ivs(v)}]" }

probe_load "X24.uclass_wrong_kind", "C:\011Str2[\000"
probe_load "X24.uclass_unrelated", "C:\012Plain\"\006a"
probe_load "X24.uclass_base", "C:\013String\"\006a"
probe_load "X24.uclass_nil", "C:\011Str20"

probe("X25.self_array") { v = load_b("[\006@\000"); v[0].equal?(v).to_s }
probe("X25.self_hash") { v = load_b("{\006@\000@\000"); v.keys[0].equal?(v).to_s }
probe("X25.self_hash_default") { v = load_b("}\000@\000"); v.default.equal?(v).to_s }
probe("X25.self_struct") { v = load_b("S:\007St\007:\006a@\000:\006b0"); v.a.equal?(v).to_s }
probe("X25.self_object") { v = load_b("o:\012Plain\006:\007@a@\000"); v.instance_variable_get("@a").equal?(v).to_s }
probe("X25.self_usermarshal") { load_b("U:\010Um2@\000").class.to_s }

probe("X26.duplicate_keys") { clean(load_b("{\007i\006i\006i\006i\007").inspect.delete(" ")) }

probe_load "X27.o_names_struct", "o:\007St\000"
probe_load "X27.o_names_string", "o:\013String\000"
probe_load "X27.S_names_plain", "S:\012Plain\000"
probe_load "X27.u_without_load", "u:\012Plain\006x"
probe_load "X27.U_without_load", "U:\012Plain0"
probe_load "X27.unknown_tag", "x"

MEMBER = utf8("\303\251")
Mem = Struct.new(MEMBER.to_sym)
probe_load "X28.struct_nonascii_member_bare", "S:\010Mem\006:\007\303\251i\006"
probe_load "X28.struct_nonascii_member_tagged", "S:\010Mem\006I:\007\303\251\006:\006ETi\006"

probe("X29.identity_subclass") do
  h = load_b("C:\007H2C:\011Hash{\006i\006i\007")
  "#{h.class} identity=#{h.respond_to?(:compare_by_identity?) ? h.compare_by_identity? : 'no such method'}"
end

# ---- dump: further cases -------------------------------------------------------
class UArr < Array
  def marshal_dump; 1; end
end
class UStr < String
  def marshal_dump; 1; end
end
class UdArr < Array
  def _dump(l); @@ret; end
  def self.ret=(v); @@ret = v; end
end
class RemovedIvar
  def _dump(l); removed(bin("x").dup); end
end
class SameClass
  def marshal_dump; SameClass.new; end
end
class NonString
  def _dump(l); 1; end
end
class Recursive
  def _dump(l); s = bin("x").dup; s.instance_variable_set("@a", self); s; end
end

def probe_dump(id) probe(id) { dumped(yield) } end
def singleton_of(o) (class << o; self; end) end
def with_ivar(o, name = "@a", value = 1) o.instance_variable_set(name, value); o end
def removed(o) with_ivar(o); o.send(:remove_instance_variable, "@a"); o end

probe_dump("D60.userdef_link_numbering") { y = bin("y").dup; u = Ud.new(with_ivar(bin("x").dup, "@a", y)); [u, y, u] }
probe("D60.own_reload") do
  y = bin("y").dup
  u = Ud.new(with_ivar(bin("x").dup, "@a", y))
  Marshal.load(Marshal.dump([u, y, u])).map { |e| e.class }.join(",")
end
probe_dump("D61.udump_object_ivar") { UdArr.ret = bin("x").dup; with_ivar(UdArr.new, "@o") }
probe_dump("D61.udump_string_ivar") { UdArr.ret = with_ivar(bin("x").dup, "@s", 2); UdArr.new }
probe_dump("D61.udump_both_ivars") { UdArr.ret = with_ivar(bin("x").dup, "@s", 2); with_ivar(UdArr.new, "@o") }
probe_dump("D62.time_with_ivar") { with_ivar(Time.utc(2000)) }
probe_dump("D63.usermarshal_object_ivar") { with_ivar(Um.new) }
probe_dump("D63.usermarshal_array") { UArr.new }
probe_dump("D63.usermarshal_array_ivar") { with_ivar(UArr.new) }
probe_dump("D63.usermarshal_string") { UStr.new(utf8("x")) }
probe_dump("D64.usermarshal_extended") { o = Um.new; o.extend(Ext); o }
probe_dump("D64.userdef_extended") { o = Ud.new(bin("x")); o.extend(Ext); o }
probe_dump("D64.subclass_extended_ivar") { s = Str2.new(utf8("x")); s.extend(Ext); with_ivar(s) }
probe_dump("D64.extend_two") { o = Plain.new; o.extend(Ext); o.extend(Ext2); o }
probe_dump("D65.prepended_singleton") { o = Plain.new; singleton_of(o).send(:prepend, Ext); o }
probe_dump("D65.prepend_after_extend") { o = Plain.new; o.extend(Ext2); singleton_of(o).send(:prepend, Ext); o }
probe_dump("D66.singleton_with_ivar") { o = Plain.new; with_ivar(singleton_of(o)); o }
probe_dump("D66.empty_singleton") { o = Plain.new; singleton_of(o); o }
if "".respond_to?(:force_encoding)
  def sjis(s) s.dup.force_encoding("Shift_JIS") end
  probe_dump("D67.encoding_name_twice") { [sjis("a"), sjis("b")] }
  probe_dump("D67.link_after_encoding_name") { x = bin("z").dup; [sjis("a"), x, x] }
  probe_dump("D67.utf16le_string") { "a\000".dup.force_encoding("UTF-16LE") }
  probe_dump("D67.utf16le_symbol") { "a\000".dup.force_encoding("UTF-16LE").to_sym }
end
probe_dump("D68.identity_default") { h = Hash.new(7); h.compare_by_identity; h }
probe_dump("D68.identity_subclass") { h = H2.new; h.compare_by_identity; h }
probe_dump("D68.subclass_default") { H2.new(7) }
probe_dump("D69.regexp_ivar") { with_ivar(Regexp.new(bin("a"))) }
probe_dump("D69.regexp_subclass") { Rx.new(bin("a")) }
probe("D69.regexp_binary_n") do
  source = bin("\xff")
  dumped(Regexp.const_defined?(:NOENCODING) ? Regexp.new(source, Regexp::NOENCODING) : Regexp.new(source, nil, "n"))
end
probe("D69.regexp_kcodes") { [eval("/a/e"), eval("/a/s"), eval("/a/u")].map { |r| dumped(r) }.join(" ") }
probe("D69.regexp_nonascii_kcodes") do
  [["EUC-JP", "\244\242", "e"], ["Windows-31J", "\202\240", "s"], ["UTF-8", "\303\251", "u"]].map do |encoding, text, flag|
    code = bin("/") + bin(text) + bin("/" + flag)
    code = (bin("# encoding: #{encoding}\n") + code).force_encoding(encoding) if code.respond_to?(:force_encoding)
    dumped(eval(code))
  end.join(" ")
end
probe("D70.marshal_dump_same_class") { dumped(SameClass.new)[0, 40] }
probe_dump("D70.udump_non_string") { NonString.new }
probe("D70.udump_recursive") { dumped(Recursive.new)[0, 60] }
probe_dump("D71.self_array") { a = []; a << a; a }
probe_dump("D71.self_hash") { h = {}; h[1] = h; h }
probe_dump("D71.self_object") { o = Plain.new; with_ivar(o, "@a", o) }
probe_dump("D71.self_struct") { s = St.new; s.a = s; s }
class Dir
  def _dump_data; bin("x"); end
end
probe_dump("D72.data_Dir") { Dir.new(".") }
probe_dump("D73.sym_empty") { "".to_sym }
probe_dump("D73.sym_with_nul") { "a\000b".to_sym }

NA_PREFIX = utf8("N\303\251")
begin
  Object.const_set(NA_PREFIX + utf8("s"), Struct.new(:a))
  Object.const_set(NA_PREFIX + utf8("h"), Class.new(String))
  Object.const_set(NA_PREFIX + utf8("m"), Module.new)
  Object.const_set(NA_PREFIX + utf8("u"), Class.new(Um))
rescue NameError => e
  puts "NOTE.const_set_more\t!#{e.class}"
end
def na_const(suffix) Object.const_get(NA_PREFIX + utf8(suffix)) end
probe_dump("D74.nonascii_struct") { na_const("s").new(1) }
probe_dump("D74.nonascii_subclass") { na_const("h").new(bin("x")) }
probe_dump("D74.nonascii_extend") { o = Plain.new; o.extend(na_const("m")); o }
probe_dump("D74.nonascii_usermarshal") { na_const("u").new }
probe_dump("D74.nonascii_member") { Mem.new(1) }
probe("D74.nonascii_member_reload") { Marshal.load(Marshal.dump(Mem.new(1))); "ok" }

[1e-3, 1e-4, 1e-5, 1.2345e-4, 10.0, 12.5, 1200.0, 1e15, 1.5e15, 1e21, 1e22, -100.0].each do |f|
  probe_dump("D75.float_#{'%.17g' % f}") { f }
end

probe_dump("D76.removed_ivar_string") { removed(bin("x").dup) }
probe_dump("D76.removed_ivar_array") { removed([]) }
probe_dump("D76.removed_ivar_hash") { removed({}) }
probe_dump("D76.removed_ivar_regexp") { removed(Regexp.new(bin("a"))) }
probe_dump("D76.removed_ivar_float") { removed("1.5".to_f) }
probe_dump("D76.removed_ivar_udump_data") { RemovedIvar.new }
probe_dump("D76.removed_ivar_usermarshal_array") { removed(UArr.new) }

if "".respond_to?(:force_encoding)
  SJIS_NAME = "A\x82\xa0".dup.force_encoding("Shift_JIS")
  Object.const_set(SJIS_NAME, Class.new)
  SJIS_CLASS = Object.const_get(SJIS_NAME)
  def reload_sjis(list) Marshal.load(Marshal.dump(list)).map { |e| e.is_a?(Module) ? "class" : e.inspect }.join(",") end
  probe_dump("D77.sjis_class_then_link") { x = bin("z").dup; [SJIS_CLASS, x, x] }
  probe("D77.sjis_class_twice") { reload_sjis([SJIS_CLASS, SJIS_CLASS]) }
  probe("D77.sjis_class_then_string") { reload_sjis([SJIS_CLASS, sjis("a")]) }
end

# These leave ivars on shared objects, so they come after the rest.
probe_dump("D58.ivar_on_nil") { with_ivar(nil); [nil, nil] }
probe_dump("D58.ivar_on_true") { with_ivar(true); [true] }
probe_dump("D58.ivar_on_fixnum") { with_ivar(7); [7, 7] }
probe_dump("D59.ivar_on_symbol") { with_ivar(:qq); [:qq, :qq] }
probe_dump("D59.ivar_on_bignum") { x = with_ivar(2**70); [x, x] }
class Fresh; end
probe_dump("D59.ivar_on_class") { with_ivar(Fresh) }

# Last: Ruby 1.8's `rational` redefines integer arithmetic.
probe("D51.load_U_rational") do
  require "rational" if RUBY_VERSION < "1.9"
  load_b("U:\015Rational[\007i\010i\011").inspect
end
if RUBY_VERSION < "1.9"
  require "complex"
  probe("D51.rational_stdlib") { dumped(Rational(3, 4)) }
  probe("D51.complex_stdlib") { dumped(Complex(1, 2)) }
end
