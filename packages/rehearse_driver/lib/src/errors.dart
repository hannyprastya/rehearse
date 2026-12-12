/// A fault the driver reports with one of Rehearse's error codes (see
/// `ErrorCodes`). The runner shows the message as it is.
final class DriverException implements Exception {
  const DriverException(this.code, this.message);
  final String code;
  final String message;

  @override
  String toString() => '$code: $message';
}

/// A method this driver doesn't have.
final class UnknownMethod implements Exception {
  const UnknownMethod(this.method);
  final String method;

  @override
  String toString() => 'no method `$method`';
}
