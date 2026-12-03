# Dumps one value per file into a directory, and prints what each holds.
#
#   ruby cross_dump.rb <dir>
require File.join(File.dirname(__FILE__), "cross_defs")
$stderr.reopen($stdout)
dir = ARGV[0]
Dir.mkdir(dir) unless File.directory?(dir)
modern = "".respond_to?(:force_encoding)
V = []
def add(name)
  V << [name, yield]
rescue Exception => e
end
add("str_utf8") { u8(["c3a9"].pack("H*")) }
add("str_binary") { ["00ff"].pack("H*") }
add("str_sjis") { raise "x" unless modern; ["8341"].pack("H*").force_encoding("Shift_JIS") }
add("str_ivar") { s = "ab".dup; s.instance_variable_set("@x", 1); s }
add("sym_ascii") { :abc }
add("sym_utf8") { u8(["c3a9"].pack("H*")).to_sym }
add("sym_binary") { ["fffe"].pack("H*").to_sym }
add("object") { o = Plain.new; o.instance_variable_set("@a", 1); o }
add("object_nonascii_class") { Object.const_get(NA).new }
add("ref_nonascii_class") { Object.const_get(NA) }
add("object_nonascii_ivar") { o = Plain.new; o.instance_variable_set(IV, 1); o }
add("float_pi") { [3.141592653589793, 0.1, 100.0, 1e22] }
add("float_1e300") { "1e300".to_f }
add("float_max") { [0x7fefffffffffffff].pack("Q").unpack("d")[0] }
add("float_denormal") { [1].pack("Q").unpack("d")[0] }
add("float_special") { [1.0 / 0.0, -1.0 / 0.0, -0.0] }
add("ints") { [2**30 - 1, 2**30, -(2**30) - 1, 2**100] }
add("time_utc") { Time.utc(2000, 1, 2, 3, 4, 5, 678901) }
add("time_local") { Time.local(2000, 1, 2, 3, 4, 5) }
add("time_offset") { Time.new(2000, 1, 2, 3, 4, 5, "+09:00") }
add("time_nsec") { Time.at(Rational(1, 3)).utc }
add("range") { [1..5, 1...5] }
add("exception") { RuntimeError.new("m") }
add("exception_raised") { begin; raise "boom"; rescue => e; e; end }
add("set") { Set.new([1, 2]) }
add("struct") { St.new(1, 2) }
add("regexp") { /ab/i }
add("regexp_utf8") { Regexp.new(u8(["c3a9"].pack("H*"))) }
add("userdef_utf8") { Ud.new(u8(["c3a9"].pack("H*"))) }
add("str_subclass") { Str2.new("x") }
add("hash_default") { h = Hash.new(7); h[1] = 2; h }
add("hash_identity") { h = {}; h.compare_by_identity; h[1] = 2; h }
add("hash_kwflag") { def self.kw(*a); a; end; (class << self; self; end).send(:ruby2_keywords, :kw); kw(:a => 1).last }
add("rational") { raise "x" unless RUBY_VERSION >= "1.9"; Rational(3, 4) }
add("complex") { raise "x" unless RUBY_VERSION >= "1.9"; Complex(1, 2) }
add("rational_18lib") { raise "x" if RUBY_VERSION >= "1.9"; require "rational"; Rational(3, 4) }
add("data") { Dt.new(1) }
add("encoding_obj") { Encoding::UTF_8 }
add("float_with_ivar") { f = 1.5; f.instance_variable_set("@a", 1); [f] }
%w[StopIteration KeyError FrozenError EncodingError Encoding::UndefinedConversionError
   Encoding::InvalidByteSequenceError FiberError ClosedQueueError NoMatchingPatternKeyError].each do |c|
  add("exc_#{c.gsub('::', '_')}") { eval(c).new("m") }
end
add("exc_uncaught_throw") { UncaughtThrowError.new(:t, 1, "m") }
add("random") { Random.new(1) }
add("date") { Date.new(2000, 1, 2) }
add("datetime") { DateTime.new(2000, 1, 2, 3, 4, 5) }
add("bigdecimal") { RUBY_VERSION < "2.0" ? BigDecimal.new("1.5") : BigDecimal("1.5") }
add("pathname") { Pathname.new("a") }
add("uri") { URI.parse("http://x/y") }
add("ipaddr") { IPAddr.new("127.0.0.1") }
add("matrix") { Matrix[[1]] }
add("ostruct") { OpenStruct.new(:a => 1) }
add("monitor") { Monitor.new }
add("sorted_set") { SortedSet.new([1]) }
add("process_tms") { (defined?(Process::Tms) ? Process::Tms : Struct::Tms).new(1.0, 2.0, 3.0, 4.0) }
add("userdef_ivar_links") do
  y = "y".dup
  s = "x".dup
  s.instance_variable_set("@a", y)
  u = Ud.new(s)
  [u, y, u]
end
add("identity_subclass") { h = H2.new; h.compare_by_identity; h[1] = 2; h }
add("struct_nonascii_member") { Mem.new(1) }
add("regexp_ivar") { r = Regexp.new("a".dup); r.instance_variable_set("@a", 1); r }
add("regexp_subclass_escapes") { Rx.new("a\\qb") }
add("usermarshal_string") { UStr.new("x") }
add("extended") { o = Plain.new; o.extend(Ext); o }
add("prepended") { o = Plain.new; (class << o; self; end).send(:prepend, Ext); o }
add("sym_empty") { "".to_sym }
add("sym_nul") { "a\000b".to_sym }
add("shared_encoding_name") { raise "x" unless modern; ["8341", "8342"].map { |h| [h].pack("H*").force_encoding("Shift_JIS") } }
V.each do |name, value|
  begin
    bytes = Marshal.dump(value)
    File.open(File.join(dir, name + ".bin"), "wb") { |f| f.write(bytes) }
    puts "#{name}\t#{d(value)}"
  rescue Exception => e
    puts "#{name}\tDUMPFAIL #{e.class}"
  end
end
