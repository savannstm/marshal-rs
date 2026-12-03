# Classes and a version-independent description, shared by writer and reader. Ruby 1.8.1 syntax.
require "set"
# A library a build lacks leaves its values out (writer) or fails their load (reader).
%w[date bigdecimal pathname uri ipaddr matrix ostruct monitor].each do |library|
  begin; require library; rescue LoadError; end
end
if RUBY_VERSION < "1.9"
  require "rational"
  require "complex"
end
def u8(s)
  s = s.dup
  s.force_encoding("UTF-8") if s.respond_to?(:force_encoding)
  s
end
NA = u8(["52c3a9"].pack("H*"))
IV = u8(["40c3a9"].pack("H*"))
begin; Object.const_set(NA, Class.new); rescue NameError; end
class Plain; end
class Str2 < String; end
class Ud
  attr_reader :s
  def initialize(s); @s = s; end
  def _dump(l); @s; end
  def self._load(s); new(s); end
end
St = Struct.new(:a, :b)
class H2 < Hash; end
class Rx < Regexp; end
module Ext; end
class UStr < String
  def marshal_dump; to_s.dup; end
  def marshal_load(s); replace(s); end
end
MEMBER = u8(["c3a9"].pack("H*"))
Mem = Struct.new(MEMBER.to_sym)
Dt = Data.define(:a) if defined?(Data) && Data.respond_to?(:define)
def hx(s) s.to_s.unpack("H*")[0] end
def d(v)
  case v
  when String
    enc = v.respond_to?(:encoding) ? "/" + v.encoding.name : ""
    "#{v.class == String ? '' : v.class.name + ':'}#{hx(v)}#{enc}"
  when Symbol
    s = v.to_s
    ":#{hx(s)}#{s.respond_to?(:encoding) ? '/' + s.encoding.name : ''}"
  when Float then "f" + ("%.17g" % v).downcase
  when Integer then v.to_s
  when nil, true, false then v.inspect
  when Array then "[" + v.map { |e| d(e) }.join(",") + "]"
  when Set then "Set(" + v.to_a.map { |e| d(e) }.sort.join(",") + ")"
  when Hash
    id = v.respond_to?(:compare_by_identity?) && v.compare_by_identity? ? " identity" : ""
    kw = Hash.respond_to?(:ruby2_keywords_hash?) && Hash.ruby2_keywords_hash?(v) ? " kwflag" : ""
    "{" + v.map { |k, e| d(k) + "=>" + d(e) }.sort.join(",") + "}" + (v.default ? " default=#{d(v.default)}" : "") + id + kw
  when Range then "Range(#{d(v.begin)},#{d(v.end)},#{v.exclude_end?})"
  when Time
    ns = v.respond_to?(:nsec) ? v.nsec : v.usec * 1000
    "Time(#{v.to_i},ns=#{ns},off=#{v.utc_offset},utc=#{v.utc?})"
  when Regexp
    extra = v.instance_variables.map { |i| ",#{hx(i)}=#{d(v.instance_variable_get(i))}" }.sort.join
    "Re(#{hx(v.source)},#{v.options & 7}#{extra})"
  when Exception then "#{v.class}(#{hx(v.message)},bt=#{v.backtrace ? v.backtrace.size : 'nil'})"
  when Class, Module then "#{v.class}:#{hx(v.name)}"
  else
    n = v.class.name
    if n == "Rational" || n == "Complex" then "#{n}(#{v.to_s})"
    elsif v.is_a?(Ud) then "Ud(#{d(v.s)})"
    elsif v.is_a?(Struct) then "#{hx(n)}struct(" + v.to_a.map { |e| d(e) }.join(",") + ")"
    elsif defined?(Dt) && v.is_a?(Dt) then "Dt(#{d(v.a)})"
    elsif n == "Encoding" then "Encoding(#{v.name})"
    else "#{hx(n)}(" + v.instance_variables.map { |i| "#{hx(i)}=#{d(v.instance_variable_get(i))}" }.sort.join(",") + ")"
    end
  end
end
